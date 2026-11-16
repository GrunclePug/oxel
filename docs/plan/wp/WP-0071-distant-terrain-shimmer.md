---
id: WP-0071
title: Write terrain's surface normal and texel offset in the form the composite reads
milestone: M3
lane: world
status: done
depends_on: [WP-0062]
builder: code-hard
reviewer: review
owns: [crates/oxel-render/**, crates/oxel-terrain/**, games/demo/tests/**, games/demo/tests/golden/**, Makefile, SPEC.md, docs/terrain.md, docs/stability.md, docs/look.md]
delegate: none
mode: single
skills: []
---

## Goal
Terrain writes its geometric normal (octahedral) and texel-centre offset into the shared attachments exactly as the composite reads them (SPEC 7.6 step 6, 7.8), so SSAO and the composite reconstruct terrain correctly, while the valley and ridge turns stay within SPEC 8.6's rotation targets. (Retitled 2026-11-14 after review 1: the unchanged renderer already met the valley and ridge targets, at 0.950/0.170 and 0.900/0.183; this correction slightly worsens ridge near-ground shimmer, re-pinned, and the street turn. Distant-shimmer stabilisation moved to WP-0091 and the street to WP-0089.)

## Context
- SPEC 8.6 (pixel stability: the anchored canvas, re-anchors, the rotation metric and its targets), 7.6 (texture sampling and the mip bias), 7 (terrain drawing to the horizon). `docs/terrain.md` records the current terrain walk: valley crawl 0.949% / shimmer 0.170%, ridge crawl 1.507% / shimmer 0.933%. Ground under 1 km is at the bound (0.161% valley, 0.145% ridge); far land at the ridge shimmers 1.207% and fills three quarters of the frame. A game measured 0.54% shimmer on a bare-terrain street view turning 120 frames, so this shows in play, not only in the ridge test.
- **Cause, as recorded.** All the shimmer comes at re-anchors, where the canvas is rasterized afresh. Distant ground at grazing angles under high-contrast scanned albedo spans several texels per canvas pixel along the view, and a fresh rasterization lands on another texel.
- **Levers**, cheapest first, each measured on the terrain walk before the next: a coarser mip bias for distant terrain (by distance or by the projected texel footprint along the view); prefiltered or averaged far albedo (a far-field material level that is already the canvas-pixel average); hysteresis at re-anchors as SPEC 8.6 names for translation. Pick what holds the targets with the least visible softening, and show near-ground shots before and after so the look doesn't lose detail where it matters. Lowering the canvas resolution, the targets or the view distance changes the spec: stop and ask.
- **Measuring.** Crawl and shimmer are computed from read-back images in Rust and are deterministic, so they need no quiet machine; frame-time guards (the 40 ms budgets) do. Report shimmer per distance band (under and beyond 1 km) as `docs/terrain.md` does now. Add a third turn on a view like a settlement street on the generated terrain (camera at standing height, a 120-frame turn) and hold it to the same targets.
- Rendering never feeds back: dumps stay identical.

**Re-evaluation note (2026-11-13).** Round 1 establishes that the tested
mip/albedo changes do not pass; it does not establish that a spec change is
necessary. Treat the recorded albedo cause as a hypothesis, not an exhaustive
diagnosis. The unchanged-renderer report reproduces the near-band counts,
but the ridge now measures 0.900% / 0.183% overall, and the failing Haven
street (2.921% / 0.900%) has no considered pixels beyond 1 km. Preserve those
reports and the parameter-grid evidence; do not repeat unchanged sweeps or
compare the 120-frame probes directly with the combined valley/ridge paths.

First investigate a concrete producer/consumer mismatch in the existing
render path. `crates/oxel-render/src/shaders/terrain.wgsl:fs_terrain` writes
`vec4<f32>(geo_n, length(p))` to `out.normal`, while the shared
`world.wgsl:FragmentOut` contract and `composite.wgsl:fs_main` require an
octahedral geometric normal in XY and the texel-centre offset in ZW.
`world.wgsl:fs_main` already encodes this correctly, including rounding the
normal to the attachment's half precision before choosing its surface axes.
The composite reconstructs the shaded point from these fields for SSAO,
and `out.prefog` includes SSAO: averaging material maps does not isolate this
path. Correcting the terrain output to the existing SPEC 7.6 step 6 / 7.8
contract needs no spec change. Its contribution to the measured shimmer
has not yet been isolated; do not promise that this correction alone passes.

If a residual remains, use short, reversible diagnostic probes on the same
street path to separate texture sampling from texel reconstruction, material
weights/height blending, lighting/shadows and SSAO. Check whether the chosen
projection/mip and reconstructed attributes remain consistent within a
surface texel across re-anchors before selecting another mitigation. Probe
knockouts are diagnostic only: restore the full specified look for acceptance.
The reference to hysteresis in SPEC 8.6 concerns distance-mip selection for
translation, not permission to retain re-anchor colour history. Replacing
SPEC 7.11's triangle-plane reconstruction with a different world-grid field,
or adding colour history under 8.8, still needs user approval; neither is
authorized by this revision. Exhaust the demonstrated contract correction
and isolate remaining failures before asking for such an architectural choice.

**Owner decision (2026-11-13 21:58).** Approved: prototype SPEC 7.11's stability change. Terrain position, normal, weights and macro variation are resolved at the primary texel centre on the terrain triangle that contains it (on the morphed surface, so morphing stays a function of eye position only), not extrapolated along the pixel's triangle plane by the screen derivatives. No colour history. Every acceptance criterion stays unchanged, frame time included. Rewrite 7.11's stability bullet to match only if the prototype meets the targets; if it doesn't, report the measurements and stop rather than widening the change.

**Owner decision (2026-11-14 00:05).** Approved one further bounded round of the SPEC 7.11 prototype, on a condition: first classify the street turn's crawling and shimmering pixels (by distance band, terrain versus other surfaces, re-anchor versus other frames, and by pass: albedo, normal, lighting and shadow, SSAO), correlated with exact texel identity and with lookup and composite-centre failures. Change the reconstruction (cross-patch lookup, the side-lookup fallback) only if that evidence shows terrain attribute reconstruction causes the street's failure. If it points elsewhere or stays inconclusive, report the evidence and stop. Still no colour history; every acceptance criterion unchanged.

**Split decision (2026-11-14, decided with Sol under the owner's standing instruction; supersedes the earlier all-path stop conditions).** Round 4's diagnosis shows the street turn's shimmer is a different primary texel after re-anchors for near ground at standing height, not terrain attribute reconstruction; the contract fix alone also fails criterion 2 at the ridge (15,748 against the pinned 15,457 of 10,691,078). So:
- This WP lands the terrain normal-encoding contract fix plus the containing-triangle reconstruction (round 3's prototype), judged on valley and ridge only. Before landing: establish correct containment and fallback behaviour (cross-patch lookup, the side-lookup fallback) and coherent shaded and composite centres (resolve the measured 1.35 m composite-centre discrepancy), and check the lookup's frame cost. Rewrite SPEC 7.11's stability bullet only for the validated implementation. If these gates fail, this WP stays incomplete.
- The street turn (standing height, 120 frames, Haven, original camera, settings and metric) and its 1.6% / 0.25% targets move unchanged to WP-0089, with this WP's diagnostics carried over. Keep its fixture and its measurements here as an independently runnable report, not an acceptance gate.
- **Quiet timing:** criterion 4's frame-time check needs a quiet machine. Do everything else first; the coordinator reserves a quiet window (shared with WP-0061) and writes the preflight before that measurement, so don't block rounds on load before then.

**Attachment-contract extension (2026-11-14, decided with Sol under the owner's standing instruction).** Approved: carry terrain's signed normal offset (the third texel-centre component the composite currently discards; the measured 1.3547 m discrepancy, against at most 0.0019 m of tangent rounding) in the HDR target's unused alpha channel, with a terrain mask bit, and reconstruct the composite centre from it. Update SPEC 7.1 and 7.6's attachment and composite contract to match, alongside the 7.11 rewrite, only for the validated implementation. No colour history; every WP-0071 acceptance gate stays unchanged, including the ridge near-ground guard that still fails (15,748 against the pinned 15,457 of 10,691,078).

**Quiet window reserved (2026-11-14 12:40).** The coordinator holds every other oxel lane and the game's lanes; nothing else builds or renders. A passing preflight is in `target/island-profile/coordinator-host.txt` (load 3.85 / 6.44 / 14.61, fresh CPU 1.96% busy, 32 CPUs). Take the comparable baseline and after terrain-walk timings (criterion 4, at most 1 ms) and any island budget checks now, each with its own fresh preflight (`python games/demo/tools/quiet_profile.py` from WP-0061's checkout works too); stop timing if contention returns. Don't run builds, `make test` or renders other than the timed runs during the window; release artifacts are already built. Finish with the timing evidence and WPO verify.

**Window answers (2026-11-14 12:58, coordinator).** Exclusivity: every other oxel lane (bodies, life, nav; WP-0061 is held behind this WP and idle) and all of the game's lanes are held for this window; nothing else builds or renders. Baseline: none is prepared. Build it yourself inside the window: export this branch's merge base with master, `df276b46ab` (0.86.0, the production renderer before this WP), with `git archive df276b46ab` into `target/wp71-baseline/src` (no worktree), and build its terrain timing executable there with its own `CARGO_TARGET_DIR=target/wp71-baseline/target`, release, `CARGO_BUILD_JOBS=8`. Builds are part of this WP's preparation and allowed in the window; timing is not, until they finish. Then run a fresh preflight: `python3 /home/grunclepug/code/.worktrees/oxel/t3-3938a50b-2b2e3be20d255268/games/demo/tools/quiet_profile.py target/island-profile/coordinator-host.txt` (the script lives in WP-0061's checkout; copy it into this checkout's tools if you need it in-tree), and time baseline and after interleaved (alternating runs, same settings), each run preceded by its own preflight. Delete `target/wp71-baseline` when done.

**Timing failed; optimization authorized (2026-11-14 13:20, decided with Sol).** Quiet alternating timing against `df276b46ab` failed criterion 4: lavapipe +14.8 / +14.4 ms (31.5 to 46.3), RTX +2.0 / +1.7 ms. Performance-only optimization rounds of the containing-triangle lookup and the attachment path are authorized: every accuracy result and criterion stays, including the +1 ms limit. The quiet window is released: use loaded timings only as diagnostic, relative evidence (pass timings, instruction or sample counts, per-pixel search iterations), give a cost breakdown that shows a plausible route to +1 ms, and stop with that breakdown when none remains. Before acceptance: revalidate every regression and retake fresh alternating quiet timings in the next coordinator-reserved window, shared with WP-0061.

**Scope decision after the cost breakdown (2026-11-14 13:30, decided with Sol; supersedes the containing-triangle scope).** The lookup costs about +1.9 ms on RTX and +14.6 ms on lavapipe with no demonstrated route to +1 ms, so it does not land here. This WP lands the terrain contract correction alone (terrain writes the shared octahedral normal and texel-centre offset the composite expects):
1. Extract the contract correction and its regression test. Remove the lookup, its caches and storage, the HDR-alpha offset and terrain mask, the composite extension, and the SPEC 7.1/7.6/7.11 rewrites. Keep the experimental evidence durably (move the lookup source, logs and the cost breakdown under `docs/` or a preserved patch that the new WP-0091 can start from; `target/` is swept).
2. Criteria 1, 3 and 4 stay unchanged. Criterion 2 changes only at the ridge: its pinned near-ground ratio becomes the measured 15,748 / 10,691,078 (291 more pixels, 1.88% relative), accepted for a correctness fix; the valley ceiling stays. Restore the contract-only references (terrain-valley was refreshed for the lookup) and name every golden.
3. Run format, lint, the complete workspace tests, build, the terrain walk and WPO verify. Criterion 4's quiet alternating timing against `df276b46ab` on both adapters is taken in the next coordinator-reserved window (shared with WP-0061); don't block rounds on load before then.
The street turn stays with WP-0089. A bounded investigation of a constant-cost representation is WP-0091.

**Re-evaluation note (2026-11-14).** The 13:30 scope decision above is newer
than this evaluator's session snapshot and governs the next builder round.
Round 7 correctly stopped under the earlier optimization boundary: the
saved alternating quiet runs genuinely fail criterion 4, and the two
reverted candidates do not establish an exhausted design. Further lookup
representations belong to the already-created WP-0091, which depends on
this WP; do not restart that investigation here or wait for it to finish.
This evaluation changes no acceptance criterion, including the ridge
ratio explicitly re-pinned by the coordinator in the scope decision.

The remaining implementation is extraction, not another timing-only round.
The current diff still contains the lookup, storage/cache, third offset,
mask and SPEC extensions; the previously checked implementation/validation
steps therefore do not describe the contract-only deliverable. The steps
below reopen that work in order. Preserve the experimental source and
measurement evidence before removing it or invoking a sweeping make target.
A reproducible patch and logs can live under the already-owned
`games/demo/tests/support/`, linked from `docs/terrain.md`; no ownership
expansion is needed. Preserve the quiet preflights, baseline/harness and
executable hashes, and cost probes without rerunning unchanged experiments.

Round 6's complete workspace pass and passing valley/ridge counts apply to
the lookup implementation, not to the forthcoming extraction. Rebase the
historical diagnosis's checked production hashes/restoration, update Try it
to the retained attachment regression, and validate the extracted renderer
afresh. Keep the street as an unchanged independent report. Quiet paired
performance and WPO verification remain required; neither the new scope nor
the historical functional pass waives them. Arrange timing with the
coordinator after extraction and functional validation, outside builds and
other renders. The saved contract-only measurements support doing this
work next, not claiming acceptance before those checks run.

**Re-evaluation note (2026-11-14).** After round 10, the remaining work is
waiting on the coordinator's reservation. The latest delivered instruction
(`inbox/delivered/1794688758255938152.md` in this WP's run directory) says
to prepare both executables, finish functional validation, report readiness
and stop until the coordinator records the next exclusive window. Round 9
completed that preparation; round 10 correctly stopped. The earlier
reservations were released at 13:20 and do not authorize new timings.

Treat reservation as a coordinator prerequisite, separate from the builder's
measurement and verification steps below. Before dispatching another builder
round, the coordinator must confirm exclusivity with WP-0061 and the other
engine/game lanes, settle stale continuations and their builds/renders, and
record the renewed reservation and its preflight here. Do not dispatch a
builder solely to request the same missing reservation. This is the already
required scheduling action, not a new user design decision or a reason to
repeat functional validation or escalate capability.

Once resumed in that window, check the prepared executable hashes against
the round-9 evidence and use those executables directly for alternating
baseline/contract-only runs, twice, with fresh passing preflights before
each run. Keep both original adapters, shots, settings and view distances.
No sweeping make target, build or unrelated render belongs in the timing
interval. If preparation has been invalidated, repair it before a renewed
window; if a preflight rejects contention, return scheduling to the
coordinator without looping. Preserve contract-only timings separately from
the rejected lookup evidence. Run required WPO verification after the timing
interval. Every acceptance criterion, including the at-most-1-ms delta,
remains unchanged; quiet performance and WPO verification are still pending.

**Quiet window 2 reserved (2026-11-14 14:46).** Every other oxel lane and all of the game's lanes are held; nothing else builds or renders. Preflight passed: load 0.50 / 3.05 / 20.73, fresh CPU 0.53% busy, 32 CPUs (`target/island-profile/coordinator-host.txt`). Run the alternating baseline/after timings on both adapters now with the prepared executables (`target/terrain-quiet/{baseline,after}-executable.txt`), each run preceded by its own preflight; stop if contention returns. Then log the result and stop; WPO verify follows outside the window.

**Re-evaluation note (2026-11-14).** After round 13, the WP supports stopping
on the rejected preflight and excluding the conflicting second pair. The
remaining block is no longer scheduling alone: the recorded first pair,
with passing preflights, is 32.25 to 34.00 ms on lavapipe (+1.75 ms,
failing criterion 4), and 1.36 to 1.39 ms on RTX (+0.03 ms). Preserve that
failure in `games/demo/tests/support/wp71-contract-validation/quiet-round13`;
do not substitute the rejected lookup evidence or the excluded second pair.
World/composite stage means rise by 0.618/0.384 ms on lavapipe. These are
leads for attribution, not components that sum to the total median delta.
The contract correction's cost has not been isolated or shown unavoidable.

Before another builder runs, the coordinator must settle both same-session
continuations and their child commands, assign one execution owner, and
record the transition out of window 2. A continuation must not overlap its
predecessor's commands; a background completion is not authority to resume
an old owner. Use separate run directories and preserve each preflight
beside its run so evidence cannot be overwritten. A passing preflight alone
does not establish exclusive ownership. The old reservation is not renewed
permission to render after the contention stop.

The next implementation step is a contract-only performance attribution
spike outside the acceptance timing interval. Use per-shot/pass samples to
separate producer encoding work from consumer work changed by the corrected
normal and centre, especially SSAO's data-dependent taps and branches in the
unchanged composite. Short reversible knockouts may diagnose cost only;
restore the specified attachments and full look before validation. Retain
only evidence-supported, correctness-equivalent optimizations within the
existing contract, including half-rounded normal axes. This does not
authorize another lookup representation, new attachments, colour history,
different reconstruction, lower quality or changed metrics. A failed pair
does not exhaust those implementation choices or require a spec decision.

Round-9 functional evidence, both prepared executable hashes, the identical
timing functions and six historical restoration checks were verified during
this evaluation. Reuse unchanged evidence; if an optimization is retained,
revalidate the affected regressions, full functional gates and prepared
binaries before requesting the next exclusive window. Then run a complete
two-pair alternating sequence on both original adapters with fresh passing
preflights, retaining all results including failures. If the unchanged gate
still fails, report the attributed cost and remaining route or concrete
boundary to the coordinator rather than repeating scheduling-only rounds.
WPO verification follows outside the timing interval. Every acceptance
criterion, Goal, Progress log and Review remains unchanged by this revision.

**Settlement (2026-11-14 15:13, coordinator).** Both round-13 continuations and their child commands have ended: no process of this WP's sessions is running (checked by PID), and no WP-0071 session request is open. The first pair (lavapipe 32.25 to 34.00 ms, +1.75 ms; RTX 1.36 to 1.39 ms, +0.03 ms) stands; the second pair is void. **Window 2 is still reserved and continues:** every other oxel lane and the game's lanes are held, and a fresh coordinator preflight just passed (`target/island-profile/coordinator-host.txt`). **The next builder session is the sole execution owner.** In that one session: run two more alternating pairs (baseline, after, baseline, after) on both adapters with a fresh preflight before each run, then log the three valid pairs' deltas and stop. Don't hand off or continue mid-timing; if the session must end early, stop the timing child first and log which runs completed.

**Re-evaluation note (2026-11-14).** After round 17, the 15:13 settlement
has been carried out: one owner completed both additional alternating
pairs, with separate logs, four passing fresh preflights and the unchanged
round-9 executables/harness. The valid lavapipe deltas are +1.75, +0.35
and +0.68 ms; RTX deltas are +0.03, +0.04 and +0.04 ms. Preserve all three
pairs and continue excluding the conflicting round-13 second pair. The
two new passing pairs do not erase the first valid failure or establish
unconditional criterion-4 acceptance.

The WP supports the builder's stop: the latest coordinator settlement
explicitly says to log the results and stop, while verification belongs
outside the timing interval. No subsequent release is recorded in Context
or the delivered inbox. The old Steps still describe the pre-settlement
state and an unperformed timing sequence; they are updated below to
distinguish completed measurement from unresolved performance acceptance.
Before another builder dispatch, the coordinator must record the end of
window 2, confirm that predecessor timing children have settled, and assign
one owner for the next work outside acceptance timing. This evaluation is
not a release of the window. Do not dispatch another round solely to ask
for that release, or repeat the completed timing sequence while waiting.

After release, resume the already-scoped contract-only cost attribution.
Use all three valid pairs, not the rejected lookup's cost breakdown. Across
these pairs, lavapipe world stage-mean increases are 0.618, 0.335 and
0.288 ms; composite increases are 0.384, 0.369 and 0.355 ms. Those means
are attribution leads, not an additive explanation of the total medians.
The unchanged harness pools twenty frames from each of nine shots into
one median. Where saved evidence is insufficient, collect per-shot/pass
samples outside acceptance timing to distinguish repeatable encoding and
corrected-data consumer costs, especially SSAO, from run variation. Do not
declare the first failure invalid, average it away, change the metric or
repeat unchanged timings until a favourable pair appears. Restore every
diagnostic knockout; retain only a measured, correctness-equivalent
optimization within the existing half-rounded attachment contract.

Round-9 functional evidence, both executable hashes, identical timing
functions and the six historical source/restoration checks still verify.
Reuse that evidence unless production inputs change. Acceptance remains
incomplete: account for the retained performance failure, revalidate any
retained optimization before fresh coordinator-reserved acceptance timing,
then complete WPO verification outside the timing interval. No capability
escalation, new spec decision, lookup work or criterion change is indicated.

**Window 2 closed (2026-11-14 15:40, decided with Sol).** The window is released; other lanes and the game run again, so no further timing counts until a new reservation. Valid quiet pairs (all retained): lavapipe +1.75, +0.35, +0.68 ms; RTX +0.03, +0.04, +0.04 ms; the round-13 second pair stays void. Criterion 4 is **unresolved**: a median chosen after the fact doesn't show the +1.75 ms pair is an outlier. This session is the sole owner. Next:
1. Attribute the variance from the saved per-shot and per-pass evidence (which shots or passes made the first pair slower, and whether the baseline or the contract run moved). Don't run new timings outside a window.
2. Declare in the Handoff, before any new measurement, the confirmation rule you will use (for example: N fresh alternating pairs in the next reserved window, pass if every pair's or the declared statistic's delta is at most 1 ms), with its reasoning from step 1.
3. Run WPO verify now, outside the window; review may proceed with criterion 4 marked unresolved. Merge waits for criterion 4.

**Criterion 4 disposition (2026-11-14 16:20, coordinator).** The Handoff's pre-declared confirmation rule is accepted: three fresh alternating baseline/after pairs on both adapters in the next coordinator-reserved window, every pair's pooled nine-shot median delta at most 1 ms on each adapter, fresh passing preflights, all results kept, stop on contention. If all three pass, criterion 4 passes and the earlier +1.75 ms lavapipe pair is recorded as an unexplained result that preceded the confirmation; if any fails, criterion 4 fails and this WP does not merge. Finish R1-F1/R1-F2 and WPO verify now; the window is arranged by the coordinator (shared with WP-0061).

**Evidence size (2026-11-14 16:22, coordinator, on review 1's note).** Don't commit about 4 MB of one-off evidence. Before merge, slim `games/demo/tests/support/` to what tests read or docs cite: the experimental containing-triangle lookup as one unified `.patch` against this WP's merge base (not whole-file source copies), a compact text or Markdown report of the timing pairs, preflights, hashes and the cost breakdown, and only the PNGs a doc links to. Drop the full-file JSON and raw logs from the repository, and keep them outside it under `target/` for the confirmation window. Aim for well under 1 MB in total, and list what was kept in the Handoff. WP-0091 starts from the patch and the report.

**Quiet window 3 reserved (2026-11-15 05:53).** Every other oxel lane and all of the game's lanes are held; nothing else builds or renders. Preflight passed: load 1.12 / 3.05 / 5.55, fresh CPU 0.37% busy (`target/island-profile/coordinator-host.txt`). The next builder session is the sole execution owner. Run the pre-declared confirmation now with the prepared executables: three fresh alternating baseline/after pairs on both adapters, each run preceded by its own preflight, every pair's pooled nine-shot median delta at most 1 ms on each adapter; keep every result and stop on contention. Do it in one session (don't hand off mid-timing); then log the three pairs and the verdict and stop. WPO verify follows outside the window.

**Re-evaluation note (2026-11-15).** Round 22 completed the accepted
confirmation, and criterion 4 now fails: lavapipe deltas are +1.13, +1.14
and +0.48 ms; RTX deltas are +0.04, +0.03 and +0.05 ms. All six fresh
preflights pass, and the raw records match `games/demo/tests/support/REPORT.md`.
Both prepared executable hashes and the recorded harness digest still match.
The earlier valid +1.75 ms failure stays evidence; the conflicting round-13
second pair stays excluded. Neither a different statistic nor another
unchanged confirmation sequence can resolve R1-F1. The reviewer is correct:
this finding remains blocking under criterion 4 and the 16:20 disposition.

R1-F2's recorded fix addresses its defect: the historical diagnostic is a
patch against a disposable `df276b46ab` export, and the live-tree source
swapper and Makefile/README/Try it entry points are removed. Both archive
patches parse; applying the diagnosis patch in memory reproduces all six
recorded historical source hashes without writing files. Keep this answer
for the next reviewer to rule on; no new
diagnostic rewrite or ownership expansion is needed. Round-9 functional
evidence and the passing round-20 verification remain historical evidence,
not a waiver of R1-F1. Round 21's verification stopped on that unanswered
finding before checks; round 22 correctly ran no verification in the window.

The WP supports the builder's stop: window 3 explicitly orders logging the
verdict and stopping. This evaluation does not release that window. Before
dispatching another builder, the coordinator must record its closure,
confirm predecessor commands have settled and assign one owner to a
contract-only cost-attribution spike. Specify when diagnostic timings are
permitted; the 15:40 instruction forbids new timings outside a window.
Arrange that diagnostic interval separately from acceptance and finish
builds first. Do not dispatch another round solely to request these actions.

The old remaining Steps still describe window 2 and a two-pair sequence;
the replacements below put the missing attribution before further acceptance.
No contract-only attribution experiment has yet isolated the repeatable
cost. Across the confirmation pairs, world stage means rise by
0.475/0.256/0.666 ms and composite by 0.379/0.387/0.378 ms. Those means
cannot explain a pooled median by addition. `times` discards the shot and
frame identities, so its saved aggregates cannot identify which shots
straddle the median. In the diagnostic harness, retain each shot name,
sample index and shadow/world/composite time, and compute the existing
pooled median from those same samples. Keep nine shots, twenty measured
frames per shot, warm-up, adapters, settings and view distances unchanged;
write the detailed records after sampling rather than during each frame.

First compare the old producer and corrected producer with the full look,
then repeat that diagnostic comparison with SSAO disabled on both sides.
Use the pass samples to distinguish producer encoding from corrected-data
consumer work. `composite.wgsl:ssao` has data-dependent bounds, mask and
facing branches; a stable composite delta makes it a lead, not a proved
cause. Restore every knockout. Choose a correctness-equivalent optimization
only after this evidence identifies work to remove, preserving half-rounded
normal axes, attachments, reconstruction and the full specified look.
The lookup cost breakdown does not attribute this correction's cost;
lookup representations still belong to WP-0091. No capability limit or
new user design decision has been demonstrated by the unattempted spike.

Revalidate any retained optimization before requesting fresh acceptance
timing under the same three-pair, every-pair-at-most-1-ms rule. Without a
measured improvement, report the attributed cost and concrete remaining
boundary to the coordinator; do not rerun unchanged acceptance timings.
All criteria, the Goal, Progress log and Review remain unchanged.
Evaluation checks: `git diff --check` passes, protected section hashes
match, and all 32 other dirty/untracked files are unchanged. No build,
render, acceptance timing or WPO verification was repeated in this
documentation-only evaluation.

**After the window 3 confirmation (2026-11-15 06:35, decided with Sol).** Window 3 is closed and released; the round-22 confirmation stands as recorded (lavapipe +1.13, +1.14, +0.48 ms; RTX +0.04, +0.03, +0.05 ms): criterion 4 fails, so this WP does not merge as it is, and the acceptance rule stays unchanged (SPEC 2 sets a separate lavapipe budget, so lavapipe stays gated). Predecessor sessions are settled: no process of this WP's checkout is running. **The next builder session is the sole owner of one bounded, attribution-led optimisation round**, with a diagnostic interval authorized now (loaded timings are relative evidence only): collect per-shot and per-pass timings; compare baseline and correction with the full look, then with SSAO disabled on both, to separate the encode's own cost from the corrected data's SSAO work. Try only evidence-supported, correctness-equivalent optimisations that keep the half-rounded axes and the full look. If one improves the cost, revalidate everything and stop for a later reserved window to rerun the unchanged three-pair confirmation. If the round yields no improvement, report the cost breakdown and stop for an exception decision. No repeated unchanged timing.

**Re-evaluation note (2026-11-15).** Round 26 supports the builder's stop:
the 06:35 decision authorized one bounded round and required stopping when
it yielded no improvement. That round collected the requested samples and
rejected its candidate; it did not establish the software cost attribution.
The checked Steps conflated collecting evidence with resolving that question.
Reopen the missing controlled spike before further implementation or acceptance.
This revision does not renew the single-round authorization or grant an exception.

R1-F1 remains BLOCKING under criterion 4 and the accepted confirmation
rule: lavapipe +1.13/+1.14/+0.48 ms includes two failures; RTX
+0.04/+0.03/+0.05 ms passes. Keep those failures, the earlier valid
+1.75 ms pair and the exclusion of the conflicting round-13 second pair.
R1-F2's fixed answer addresses its defect: the diagnosis applies only to
a pinned export, with no live-tree swapper or Makefile/README/Try it entry.
The patch reproduces all six historical production hashes and the diagnostic
fixture bytes in memory. Retain that answer for the next reviewer; no
further archive rewrite is needed.

All six round-26 raw-log digests, three diagnostic executable digests,
180 distinct shot/frame records per adapter per run, pooled medians and
restored shader hashes check. Software full-look old/correct medians
45.500/34.384 ms are confounded by the old ridge/valley-dusk shots at
224.744/176.192 ms. SSAO-off +0.417 ms and RTX composite mean deltas
+0.048 ms full-look / +0.008 ms off do not identify the failing software
full-look cost. The fixed-index candidate's +12.281/+0.218 ms comparisons
show no measured improvement; large world-pass movement despite a
composite-only candidate also prevents treating them as isolated shader
costs. No cost inevitability, capability limit or need for a performance
exception follows from these loaded comparisons.

Before another builder dispatch, the coordinator must explicitly authorize
further diagnostic work, settle predecessor commands, assign one owner and
reserve a quiet diagnostic interval with the other engine/game lanes held.
Prepare builds first. Do not dispatch another builder merely to request
that reservation. In the interval, collect controlled old/correct full-look
and SSAO-off pairs with fresh per-run preflights and the existing detailed
harness, retaining all results. Attribute software cost at the actual median
shots and pass samples before choosing another correctness-equivalent
optimization. This is diagnostic work, not another unchanged acceptance
confirmation. Stop on contention and return scheduling to the coordinator.

Production shaders, SPEC and acceptance timing functions are unchanged;
reuse their functional evidence. The baseline executable still matches,
but the prepared after-executable no longer matches its historical hash:
repair and record it before future acceptance timing, outside any timed
interval. The unchanged three-pair/every-pair-at-most-1-ms rule and final
WPO verification still apply after a measured improvement and revalidation.
No build, render, timing or WPO verification was repeated in this evaluation.
Two initial archive-check scripts rejected patch-format assumptions; corrected
read-only checks validate both patches against the pinned baseline in memory.
`git diff --check` passes. Goal, acceptance criteria, Progress log and Review
section hashes and all 33 other dirty/untracked files are unchanged.

**Exception granted (2026-11-15 07:15, decided with Sol).** Criterion 4 is rewritten above: RTX stays gated (it passes, +0.03 to +0.05 ms), and the lavapipe +1 ms limit is waived for this correctness fix only. Answer R1-F1 as an accepted exception (`wpo finding`), preserving its failed lavapipe measurements and that full-look attribution on lavapipe stays unresolved (RTX shows the cost is SSAO on correct data). No further timing or attribution: run WPO verify on the current tree and go to review.

**Review 2 returned no verdict (2026-11-15 07:41, coordinator).** The reviewer ended its turn while waiting for its own test run. It left these findings, which the coordinator confirmed with `git diff df276b46ab -- docs/terrain.md docs/stability.md`:
- BLOCKING: the WP deletes unrelated text. `docs/terrain.md` loses its opening overview of `oxel-terrain` (recipe and seed to world, the determinism guarantee) and the relief image. `docs/stability.md` loses its opening measurement-setup paragraph (lavapipe and LLVM versions, resolution, field of view, 60 fps, reproducibility). Restore both, and put this WP's new sections after them. Keep only the edits that update this WP's own numbers.
- Small: `REPORT.md:16` still calls quiet performance "unresolved", but criterion 4 is now settled by the exception. The attribution note's line 98 mentions the coordinator; reword it neutrally. Remove the review-1 leftovers if they are cheap: the stale `distant_mip_probe`, `make terrain-probe`, and the capture that `turn_crawl` writes on every turn.
No new timing. Run WPO verify, then go to review.

## Deliverables
- The stabilization in the terrain renderer; valley and ridge meeting SPEC 8.6, plus the independently runnable unchanged street report for WP-0089; updated goldens, each inspected; `docs/terrain.md` and `docs/stability.md` with before and after tables.

## Steps
- [x] Reproduce the recorded valley and ridge numbers and add the street turn.
- [x] Add a focused rendered-terrain regression for the normal/texel-centre attachment contract; reproduce the mismatch and correct terrain encoding to match the world/composite path, without changing SPEC.
- [x] Measure that correction with the existing street probe, then the full banded terrain walk. If targets still fail, isolate the remaining contributions with the diagnostic probes above before further parameter tuning; retain measured evidence for each useful trial.
- [x] Preserve the experimental lookup source/reproduction patch, quiet timing evidence and cost probes durably in owned paths for WP-0091, and link them from `docs/terrain.md`, before removing code or running make targets that sweep `target/`.
- [x] Extract the terrain oct-normal/tangent-offset contract correction and its rendered regression. Remove the containing-triangle lookup, storage/cache, HDR-alpha normal offset, terrain mask, composite extension and SPEC 7.1/7.6/7.11 rewrites, as the 13:30 scope decision requires. Do not start another lookup prototype here.
- [x] Match the near-band guards to the current criterion 2, keeping the valley ceiling unchanged. Restore the contract-only terrain-valley reference; inspect near-ground before/after shots and every retained changed golden, name each with its reason, and compare simulation dumps. Keep the original paths, camera settings, resolution, view distance and metric.
- [x] Rebase the historical diagnosis's checked source restoration for the extracted renderer. Update terrain/stability tables, Try it and Handoff to distinguish the contract-only result from experimental lookup evidence. Run format, lint, complete workspace tests, locked release build, the full terrain walk and independent street report; historical lookup passes do not validate the extraction.
- [x] Coordinator settled the overlapping round-13 continuations and child commands and assigned one execution owner in the 15:13 settlement. Round 17 used that ownership and separate evidence directories; the conflicting round-13 second pair remains excluded.
- [x] Complete the 15:13 settlement's two additional alternating pairs on both original adapters with unchanged prepared executables/settings and a fresh preflight before each run. Preserve all three valid pairs, including the first +1.75 ms lavapipe failure. This completes the requested measurement sequence, not performance acceptance.
- [x] Window 2 was closed at 15:40. Round 20 analyzed its three valid pairs, documented the missing shot-level evidence and declared the confirmation rule; the coordinator accepted that rule at 16:20. Keep all valid results and the excluded pair's disposition.
- [x] Archive the historical street diagnosis against a disposable pinned export and remove live-tree swapping and entry points (R1-F2). Retain the compact report, two patches and four linked PNGs; round 21 records the fix and evidence reduction.
- [x] Complete window 3's three fresh alternating confirmation pairs with unchanged prepared inputs and six passing preflights. Record criterion 4 FAIL on lavapipe (+1.13/+1.14/+0.48 ms), RTX pass (+0.04/+0.03/+0.05 ms), and leave R1-F1 open. Completion of measurement is not performance acceptance.
- [x] Coordinator prerequisite before another builder dispatch: record window 3 closure, confirm predecessor commands have settled, assign one execution owner and explicitly authorize a diagnostic timing interval for the attribution spike. Prepare diagnostic builds before that interval. This evaluation does not release the window; do not dispatch another scheduling-only round or restart a predecessor from a completion notice.
- [x] Round 26 added shot/frame/pass records and collected old/correct full-look and SSAO-off comparisons with the unchanged nine-shot, twenty-frame sampling and pooled median. Preserve all six runs and the rejected fixed-index candidate/control evidence. Every knockout is restored and no production optimization remains. Record collection is complete; software full-look attribution remains inconclusive under load.
- [x] Apply the 2026-11-15 07:15 exception decision: further diagnostics, optimization and acceptance timing are superseded. Preserve all failed software measurements and unresolved software full-look attribution; RTX passes the unchanged three-pair gate. SPEC 2 software budget remains with WP-0061.
- [x] Answer R1-F1 as an accepted exception through the finding ledger and retain R1-F2 fixed. Update the compact evidence report and current terrain/stability documentation. No production change: reuse round-9 functional, build and dump evidence.
- [x] Complete fresh WPO verification on the current contract-only tree and record its result. Let the verifier set review status.

## Acceptance criteria
1. Valley and ridge, on their original combined paths, each meet at most 1.6% crawl and at most 0.25% shimmer overall, with zero crawl between re-anchors (the terrain walk report shows it). The street turn moves to WP-0089; its report still runs and is recorded here.
2. Shimmer of ground under 1 km stays within the exact pinned ratios: valley 116,045 / 71,938,626 (0.161%, unchanged), ridge 15,748 / 10,691,078 (0.147%, re-pinned 2026-11-14 for the contract correction, from 15,457).
3. Near-ground shots before and after are in the Handoff and were inspected; every changed golden is named with why.
4. RTX terrain-walk GPU frame time increases by at most 1 ms in every pair under the existing three-pair quiet confirmation protocol: unchanged baseline, sampling, settings and view distances, fresh passing preflights, and reported load. For this terrain G-buffer contract correction only, the lavapipe +1 ms delta limit is waived (decided with Sol, 2026-11-15); its confirmation deltas of +1.13 / +1.14 / +0.48 ms and the earlier valid +1.75 ms failure are kept with their attribution limits. SPEC 2's lavapipe budget is unchanged; WP-0061 owns meeting it with the corrected renderer. Dumps remain unchanged. `make lint` and `make test` pass.

## Verify
```
make lint
cargo test -p oxel-render
make terrain-walk
```

## Out of scope
- Translation shimmer, foliage (WP-0062), water.

## Progress log
- 2026-11-13 20:27 [runner] round 1 started for builder code-hard
- 2026-11-13 20:29 [builder gpt-sol-high] Read stability and terrain spec; baseline terrain walk compiling; added standing-height 120-frame turn at pinned Haven town before renderer changes. Quiet timing currently unavailable with load average 40.
- 2026-11-13 20:33 [builder gpt-sol-high] Unchanged-renderer crawl baseline: valley 0.950/0.170, ridge 0.900/0.183, Haven street 2.921/0.900 percent; no crawl without reanchor. Ridge differs from historical record; pinned near bands reproduce 0.161/0.145. Captured and inspected baseline scree and ridge images.
- 2026-11-13 20:38 [builder gpt-sol-high] Measured first lever: +2 distant mip bias beyond 1 km leaves all crawl and shimmer counts unchanged because near-map LOD cap also caps wide maps. Full-chain probe bias 0 improves street shimmer to 0.7352; bias 0.5 to 0.6456. Sweeping 1, 2 and 4 next. Timing under concurrent rendering is not quiet evidence.
- 2026-11-13 20:41 [builder gpt-sol-high] Completed full-chain bias grid 0, 0.5, 1, 2, 4 over 30-150 m: street shimmer 0.7352, 0.6456, 0.6503, 0.5955, 0.5115 percent; still fails crawl. Inspected street at bias 4; far detail visibly softens. Next measure closer footprint transition preserving nearest 4 m.
- 2026-11-13 20:47 [builder gpt-sol-high] Closer 4-30 m grid completed: street shimmer at bias 0.5, 1, 2, 4 is 0.6093, 0.5980, 0.5269, 0.4273 percent, still over target. Testing full-size texel shading snap next; fixed 4 m shading snap may be the remaining limit.
- 2026-11-13 20:54 [builder gpt-sol-high] BLOCKED for spec decision: approve a world-grid terrain shading cache replacing per-triangle reconstruction in SPEC 7.11, or retained re-anchor colour history added to SPEC 8.8? Recommend the world-grid cache to avoid temporal smearing. Measured bias grids, full shading snap and averaged material all miss street targets; renderer restored, failing street guard and evidence retained. Quiet timing also unavailable. Full lint/test/verify not claimed.
- 2026-11-13 20:55 [runner] builder session ran on gpt-sol-high
- 2026-11-13 20:55 [runner] builder reported blocked; a re-evaluation decides whether the block is real
- 2026-11-13 20:55 [runner] re-evaluating: its builder reported itself blocked
- 2026-11-13 20:58 [runner] evaluator session ran on gpt-sol-xhigh
- 2026-11-13 20:58 [runner] re-evaluation decided revise
- 2026-11-13 20:58 [runner] round 2 started for builder code-hard
- 2026-11-13 21:01 [builder gpt-sol-high] Rendered attachment regression fails on the original terrain shader: unsnapped W contains distance (half bits 22845), expected zero. Corrected terrain to world oct-normal and texel-offset contract with half-rounded axes. Measuring correction with the existing probe next.
- 2026-11-13 21:03 [builder gpt-sol-high] Attachment regression now passes. Corrected 120-frame probes: valley 2.3491/0.3080, ridge 2.2989/0.5427 percent, zero between-anchor crawl. Full walk and SSAO knockout are running; initial lint found two chunks_exact warnings in the new test, fixed with as_chunks. Acceptance and quiet timing are not claimed.
- 2026-11-13 21:04 [builder gpt-sol-high] SSAO knockout still fails at 2.9100/0.8906 street crawl/shimmer; correction full look is 3.1719/1.2197, so SSAO adds instability but is not the only cause. Running isolated albedo, uniform-material lighting, weights and sun-shadow knockouts, restoring full shader afterward. Lint passed after fixes. Workspace test aborted on a missing built executable during concurrent sweep; will rerun serially.
- 2026-11-13 21:06 [builder gpt-sol-high] Knockouts isolate street residual: unlit albedo 2.8541/0.8155, uniform-material full lighting 1.2679/0.3005, weights 0..2 debug 0.8441/0.0932 percent. Removing sun shadows with SSAO off changes no counts (2.9100/0.8906). Testing reconstructed normal, primary texel phase and LOD/projection fields next. Full walk ended with signal exit 143 after valley slow report; no complete walk result yet.
- 2026-11-13 21:09 [builder gpt-sol-high] Field probes show primary texel phase effectively fixed (0.0003/0.0002), mip/projection changes small (0.0985/0.0010), but reconstructed normal RGB varies (1.0398/0.2143). These debug metrics have different contrast and are not additive. Testing actual triangle normal for SSAO reconstruction, keeping full material and lighting, before further mitigation.
- 2026-11-13 21:10 [builder gpt-sol-high] Actual triangle normal in attachment reduces full street to 2.9412/0.9428 but still fails. Sweeping wide-map bias 0,1,2,4,8 with full material, lighting, SSAO and triangle-plane attachment; restored contract shader afterward. Report now accumulates near-band and overall percentage failures to preserve all three views instead of stopping at the first miss.
- 2026-11-13 21:15 [builder gpt-sol-high] Corrected attachment plus actual plane normal and full wide-map mip sweep 0,1,2,4,8 gives street shimmer 0.7741,0.6849,0.6277,0.5417,0.5420 percent. Best crawl 2.5152 also fails. This saturates by +4; no further mip tuning is supported. Checking matching primary centres against carried normals across reanchors, then full report and serial checks.
- 2026-11-13 21:16 [builder gpt-sol-high] Matched-primary-centre probe finds 10820 changed half-precision oct-normal encodings among 19706 matching centres across street reanchors at 30..200m. Primary centre positions were keyed as attachment half words; the height field is single-valued. Removed temporary readback API and injected-attachment test after measurement; full production shader restored with contract correction only. Inspected before/after scree and ridge: no added material blur. Serial workspace test and full banded report are running.
- 2026-11-13 21:21 [builder gpt-sol-high] Full acceptance report completed and fails ridge near shimmer (15748 vs pinned 15457 / 10691078) plus street 3.172/1.220. Valley improves to 0.927/0.148 overall, near 0.139. Loaded timings 47.32/78.75 ms software, 0.14/0.18 ms RTX; not quiet evidence. Pinned island replay dump passes. Lint and release build pass. Refreshed and inspected 3 foliage, 6 terrain and exact-water-sea goldens for corrected point reconstruction; rerunning workspace tests.
- 2026-11-13 21:24 [builder gpt-sol-high] Strengthened rendered contract test with a 45-degree plane: oct XY must be (-0.5,0.5), unlike raw XYZ. Restricted fixture checks to 20 m to exclude patch skirts/finite-field edges; flat and sloped cases now pass with snapping on and off. Final workspace test continues; final Clippy checks this test addition.
- 2026-11-13 21:29 [builder gpt-sol-high] Completed full corrected-path measurement and residual isolation before tuning. Preserved parameter-grid evidence and all exact near-band guards. Eleven affected goldens were inspected and updated, including exact-water-river after its focused rerun. Flat and sloped attachment regression, final Clippy, release build and pinned replay dump pass. Final workspace tests continue through headless integrations.
- 2026-11-13 21:39 [builder gpt-sol-high] Full workspace run stops only at five changed island reference images after all ten headless tests and pinned island replay pass. Refreshed and inspected island-0000,0240,0420,0540,0780. Height-blend knockout in unlit albedo is 2.8537/0.8153 versus 2.8541/0.8155, negligible; uniform albedo plus macro tint alone is 0.3077/0.0672. Measuring the earlier fully averaged far-material bound again with corrected attachment and actual plane normal to close that remaining comparison, then restoring production shading.
- 2026-11-13 21:48 [builder gpt-sol-high] BLOCKED for design approval: approve changing SPEC 7.11 so terrain position, normal, weights and macro variation are resolved at the primary texel centre using its containing triangle, instead of screen-derivative extrapolation from the pixel triangle? Recommend this deterministic spatial lookup, with no colour history. Contract correction and residual isolation are complete; matched centres still change normals, filtering saturates, and averaged full-look material still fails. Final lint, release build, renderer tests, fixture checks and pinned dumps pass as detailed in Handoff; full workspace rerun and quiet timing remain pending. No spec, version, commit or push change was made.
- 2026-11-13 21:49 [runner] builder session ran on gpt-sol-high
- 2026-11-13 21:49 [runner] builder reported blocked; a re-evaluation decides whether the block is real
- 2026-11-13 21:49 [runner] re-evaluating: its builder reported itself blocked
- 2026-11-13 21:53 [evaluator gpt-sol-xhigh] Re-evaluation: needs user decision. Recommend approving a bounded SPEC 7.11 prototype resolving terrain position, normal, weights and macro variation from the triangle containing the primary texel centre instead of pixel-triangle derivative extrapolation, with no colour history and all acceptance criteria unchanged. Saved full walk still fails street 3.172/1.220 percent and ridge near 15748 vs pinned 15457/10691078. Actual-plane, mip-saturation and averaged-material probes also fail. This supports evaluating the replacement, not a claim it will pass; exact-identity regression, complete workspace validation and quiet timings remain pending.
- 2026-11-13 21:54 [runner] evaluator session ran on gpt-sol-xhigh
- 2026-11-13 21:54 [runner] re-evaluation decided needs-user Approve a SPEC 7.11 prototype resolving terrain shading attributes from the triangle containing the primary texel centre instead of extrapolating from the pixel's triangle, with no colour history and all acceptance criteria unchanged?
- 2026-11-13 21:54 [runner] re-evaluation needs a user decision: Approve a SPEC 7.11 prototype resolving terrain shading attributes from the triangle containing the primary texel centre instead of extrapolating from the pixel's triangle, with no colour history and all acceptance criteria unchanged?
- 2026-11-13 21:58 [orchestrator] owner approved the SPEC 7.11 texel-centre prototype (see Context); status in_progress; resumed
- 2026-11-13 22:33 [runner] round 3 started for builder code-hard
- 2026-11-13 22:35 [builder gpt-sol-high] Implemented bounded primary-centre triangle lookup using the existing packed patch mesh and eye-only morph; short comparable probe compiling and running. No spec rewrite or target changes.
- 2026-11-13 22:36 [builder gpt-sol-high] Primary-centre prototype short probe misses street at 3.1153/1.1360 percent, valley 2.2985/0.2723, ridge 2.2970/0.5410; all between-anchor crawl zero. Full walk running. Contract fixture caught unsnapped coordinate roundoff; fixed without altering snapped path. Owner stop condition applies if full acceptance misses; no spec rewrite.
- 2026-11-13 22:38 [builder gpt-sol-high] Preserved failed bounded prototype source and patch under target/terrain-centre-prototype; restored production attachment correction. Inspected scree/ridge: near detail remains sharp. Documented patch-boundary, finite side-walk and unproven composite-centre limitations; full walk continues on compiled prototype. No new golden or spec change.
- 2026-11-13 22:40 [builder gpt-sol-high] BLOCKED at owner stop boundary: approved bounded prototype still misses street limits, so no wider stabilization or SPEC rewrite is authorized in this round. Restored renderer, focused attachment test passes; preserved source, captures and limitations in Handoff. Full prototype walk and final lint pending completion.
- 2026-11-13 22:40 [builder gpt-sol-high] Full prototype valley completes at 0.908/0.134 percent overall, near shimmer 90291/71938626 (0.126 percent); ridge running. Restored renderer make fmt-check lint and diff check pass. Acceptance still fails the measured short street; quiet timing remains unavailable.
- 2026-11-13 22:42 [builder gpt-sol-high] Full bounded-prototype walk FAILS only street at 3.115/1.136 percent; valley 0.908/0.134, ridge 0.898/0.182, both exact near guards pass and zero between-anchor crawl. Loaded times 49.22 ms software / 2.21 ms RTX are not quiet evidence. Preserved report and sources; docs and Handoff updated; restored attachment test, fmt-check, lint and diff check pass. Stopped per owner instruction, status blocked; no verify or full workspace pass claimed.
- 2026-11-13 22:42 [runner] builder session ran on gpt-sol-high
- 2026-11-13 22:42 [runner] builder reported blocked; a re-evaluation decides whether the block is real
- 2026-11-13 22:42 [runner] re-evaluating: its builder reported itself blocked
- 2026-11-13 22:44 [evaluator gpt-sol-xhigh] Re-evaluation after round 3: needs user decision under the explicit owner stop condition. Saved full prototype walk fails street 3.115% crawl / 1.136% shimmer; valley, ridge, exact near guards and between-anchor crawl pass. Source confirms patch-local clamping and an eight-step side lookup with unchecked fallback; exact texel identity and composite-centre equality remain unverified, so the approved design is not exhausted. Recommend one further bounded SPEC 7.11 prototype round to resolve cross-patch lookup and verify exact texel identity and composite-centre reconstruction, with no colour history and all acceptance criteria unchanged. Quiet timings, full workspace pass and WPO verification remain pending. Evaluation details recorded in WP-0071; git diff --check passes.
- 2026-11-13 22:45 [runner] evaluator session ran on gpt-sol-xhigh
- 2026-11-13 22:45 [runner] re-evaluation decided needs-user Approve one further bounded SPEC 7.11 prototype round to resolve cross-patch lookup and verify exact texel identity and composite-centre reconstruction, with no colour history and all acceptance criteria unchanged?
- 2026-11-13 22:45 [runner] re-evaluation needs a user decision: Approve one further bounded SPEC 7.11 prototype round to resolve cross-patch lookup and verify exact texel identity and composite-centre reconstruction, with no colour history and all acceptance criteria unchanged?
- 2026-11-14 00:05 [orchestrator] owner approved one more prototype round, diagnosis first (see Context); status in_progress; resumed
- 2026-11-14 10:27 [runner] round 4 started for builder code-hard
- 2026-11-14 10:29 [builder gpt-sol-high] Read complete round-4 request and relevant spec contracts. Implementing correlated street diagnostic readback before any reconstruction change; no acceptance input or spec changed.
- 2026-11-14 10:34 [builder gpt-sol-high] Added exact-f32 diagnostic transport, geometry-preservation assertions, full-look failure masks, pass metrics, and patch/lookup/composite error correlation on the unchanged round-3 prototype. Initial diagnostic run failed on a counter array bound; fixed and rerunning. No reconstruction mitigation selected.
- 2026-11-14 10:37 [builder gpt-sol-high] Correlated prototype diagnosis passed: all 107608 shimmer pixels are under-1-km terrain at reanchors; 220 lookup misses, 222 patch crossings, 88213 composite-centre errors above 1 mm. Full no-SSAO still fails at 2.8419/0.7957 percent; sun-shadow metric is zero. Exact matching identities show only 223 changed geometric normals and 194 changed albedos above tolerance among shimmer pixels. Evidence does not support lookup repair as a sufficient street stabilization. Preserving diagnostic then restoring production and stopping under owner condition.
- 2026-11-14 10:46 [builder gpt-sol-high] Packaged diagnosis reproduces exact round-3 full-look counts and restores production sources: 1 passed in 234.48 s. Full composite-centre error exceeds 1 mm on 88221 shimmer pixels; 75447 have no primary-key match among metric four samples. Format check and production workspace lint pass; renderer unit suite 94 passed and integrations continue. Updated evidence, Try it and reproduction instructions. Owner stop condition prevents further reconstruction changes; final validation remains.
- 2026-11-14 10:50 [builder gpt-sol-high] BLOCKED under diagnosis-first owner stop condition: street remains 3.1153/1.1360 percent and lookup failures or changed carried attributes do not explain the target miss. Owner decision needed for next bounded investigation of primary-texel visibility/minification and composite-centre/SSAO behaviour. Retained executable diagnosis and complete evidence; production restored, no spec or golden change this round. Final fmt-check, workspace lint, all renderer tests and docs, diagnostic release Clippy, release build and diff check pass. Full workspace tests, quiet timing and WPO verify remain pending; no acceptance pass claimed.
- 2026-11-14 10:51 [runner] builder session ran on gpt-sol-high
- 2026-11-14 10:51 [runner] builder reported blocked; a re-evaluation decides whether the block is real
- 2026-11-14 10:51 [runner] 3 re-evaluations have not made it converge; handed to the orchestrator
- 2026-11-14 11:05 [orchestrator] split decided with Sol (Context): land contract fix plus containing-triangle reconstruction on valley/ridge; street target moves to WP-0089; quiet timing in a coordinator-reserved window; status changes_requested
- 2026-11-14 11:15 [runner] round 5 started for builder code-hard
- 2026-11-14 11:17 [builder gpt-sol-high] Round 5 read complete. Split accepted; investigating composite-centre gate first. Existing two tangent offsets cannot carry a general containing-triangle displacement. Separating normal-component loss from quantization before proposing any attachment contract extension.
- 2026-11-14 11:18 [builder gpt-sol-high] Potential design decision for composite gate: authorize terrain to carry the signed normal displacement in an unused HDR alpha channel, with an explicit terrain mask bit, and extend SPEC 7.6 step 6 and composite reconstruction accordingly? Recommend this minimal spatial encoding extension; keep geometric normal, debug distance, metric and colour-history prohibition unchanged. Diagnostic decomposition running before any production change.
- 2026-11-14 11:19 [builder gpt-sol-high] Separated street acceptance from valley/ridge exactly as split requires; added independently runnable make terrain-street with original fixture. Extended diagnostic transport to report the discarded normal displacement separately from tangent rounding, and added an analytic reconstruction check. Full correlated run is in progress; production and SPEC unchanged.
- 2026-11-14 11:21 [builder gpt-sol-high] Composite gate isolated: full 120-frame diagnostic reproduces 295104 crawl and 107608 shimmer exactly, 1 passed in 141.75s. Maximum discarded normal displacement is 1.3546716m versus at most 0.0019107m tangent rounding; 88058 shimmer pixels lose over 1mm normal displacement. This is an encoding limitation independent of lookup repair. Need approval to extend SPEC 7.6 step 6 and carry a third signed displacement coordinate; no production contract or SPEC change made. Checking independent street target and diagnostic analytic test next.
- 2026-11-14 11:23 [builder gpt-sol-high] Independent make terrain-street passes as a report: original full-look 3.1719/1.2197 percent, zero between-anchor crawl, 11.17s. Encoding analytic test passes. Initial format check failed on wrapping the street condition; corrected and rerunning production fmt/lint and diagnostic Clippy. Status blocked on explicit approval to extend the SPEC 7.6 attachment contract with the measured missing normal displacement coordinate; lookup and acceptance remain incomplete. No quiet timing requested yet.
- 2026-11-14 11:24 [builder gpt-sol-high] Production make fmt-check lint passes. Diagnostic release Clippy caught two disallowed powi calls in error decomposition; replaced with explicit multiplication and rerunning scoped Clippy plus full correlated diagnostic. Split fixture reports remain unchanged. Composite encoding decision and all uncompleted acceptance gates are documented in Round 5 Handoff.
- 2026-11-14 11:26 [builder gpt-sol-high] Round 5 complete at design boundary: final correlated diagnosis passes in 120.48s with identical counts and errors; scoped release Clippy passes in 4.77s; production fmt/lint, analytic encoding test, independent street report and diff check pass. Four production source SHA-256 baselines verified restored. Handoff and Try it updated. Blocked pending explicit approval to add the third signed normal-offset component to SPEC 7.6 attachment/composite contract; no production stabilization, SPEC rewrite, full workspace pass, quiet timing or WPO verify claimed.
- 2026-11-14 11:27 [runner] builder session ran on gpt-sol-high
- 2026-11-14 11:27 [runner] builder reported blocked; a re-evaluation decides whether the block is real
- 2026-11-14 11:27 [runner] re-evaluating: its builder reported itself blocked
- 2026-11-14 11:31 [evaluator gpt-sol-xhigh] Re-evaluation after round 5: needs-user. The split authorizes containing-triangle reconstruction and coherent centres, but the proposed signed normal offset in HDR alpha plus terrain mask extends SPEC 7.1/7.6 beyond the approved 7.11 rewrite. Recommend approving that bounded spatial encoding extension with no colour history and all acceptance gates unchanged. Checked source and saved final diagnostic: 1 passed in 120.48 s, 1.3546716 m discarded normal displacement versus at most 0.0019107027 m estimated tangent rounding; four production SHA-256 baselines match. Production ridge near shimmer still fails at 15748 versus pinned 15457 of 10691078. Containment/fallback, new centre coherence, full workspace tests, quiet comparable timings and WPO verify remain pending. No render inputs changed or expensive checks repeated; evaluation is recorded in the WP and git diff --check passes.
- 2026-11-14 11:31 [runner] evaluator session ran on gpt-sol-xhigh
- 2026-11-14 11:31 [runner] re-evaluation decided needs-user Approve a bounded SPEC 7.1/7.6 attachment-contract extension carrying terrain's signed normal offset in an unused HDR alpha channel with a terrain mask bit, with no colour history and all WP-0071 acceptance gates unchanged?
- 2026-11-14 11:31 [runner] re-evaluation needs a user decision: Approve a bounded SPEC 7.1/7.6 attachment-contract extension carrying terrain's signed normal offset in an unused HDR alpha channel with a terrain mask bit, with no colour history and all WP-0071 acceptance gates unchanged?
- 2026-11-14 11:35 [orchestrator] signed normal offset in HDR alpha approved, decided with Sol (Context); status changes_requested; resumed
- 2026-11-14 11:32 [runner] round 6 started for builder code-hard
- 2026-11-14 11:35 [builder gpt-sol-high] Round 6 implements approved signed normal offset with terrain mask plus global selected-patch lookup and explicit failed-side fallback. Focused rendered attachment test passes, 1 test in 3.62s. Measuring original combined paths next; containment and centre regressions remain to complete.
- 2026-11-14 11:40 [builder gpt-sol-high] Round 6 combined functional metrics pass: valley 0.906/0.133 percent, near 89605/71938626; ridge 0.897/0.181, near 15049/10691078; zero between-anchor crawl. Street report remains 3.125/1.244 for WP-0089. Inspected before/after scree and ridge with preserved near detail. Actual half-float offset regression passes below 2mm and forced cross-patch search passes. Full tests and quiet coordinator timing window remain next.
- 2026-11-14 11:42 [builder gpt-sol-high] Full walk passes in 240.81s. Loaded timing is not acceptance: llvmpipe median 57.16ms, RTX 0.30ms. Composite regression now exercises the actual composite shader and attachments, forced neighbour search, unsnapped path and rejected side lookup. Side fallback test exposed coordinate roundoff; fixed by preserving the original raster point on failure. Added immutable eye/selection lookup caching to avoid per-frame geometry uploads. Request coordinator quiet-window preflight for comparable baseline/after and island budgets after functional validation; full workspace tests underway.
- 2026-11-14 11:43 [builder gpt-sol-high] Actual composite and failed-side fallback regression passes, 1 test in 1.14s. First make test aborted at foliage because concurrent make sweep removed its executable; no full workspace pass claimed. Remaining make runs will be serial. Final walk running after fallback and geometry-cache fixes; spec and evidence updated to the approved spatial contracts.
- 2026-11-14 11:47 [builder gpt-sol-high] Final combined walk passes in 260.04s with identical accepted pixel counts after fallback correction and geometry caching. Loaded CPU prepare median falls to 0.76ms software and 0.47ms RTX; GPU 63.18/0.34ms is not quiet evidence. Terrain fixtures 4 passed, 1 failed only terrain-valley golden at 289/82944 pixels; inspected and refreshed that reference for containing-triangle shading and corrected composite centre. Forest fixture and island replay dump pass; remaining island and serial full-workspace validation next.
- 2026-11-14 11:51 [builder gpt-sol-high] Forest test passes in 74.09s; both island tests pass in 220.58s including pinned dump and fresh-process goldens; all 5 terrain fixtures now pass in 113.04s after the inspected valley reference refresh. Starting final serial make lint test build. Functional work complete; coordinator quiet preflight, comparable 1ms terrain delta and island budgets still required.
- 2026-11-14 12:01 [builder gpt-sol-high] Final serial workspace run passes all ten headless integrations in 332.23s, including fresh-process/save-load continuity and simulation isolation; no failures so far. Island suite now running, followed by remaining workspace suites, docs and release build. Quiet timing remains coordinator-owned and unavailable without preflight.
- 2026-11-14 12:10 [builder gpt-sol-high] Final workspace reached renderer units with all demo and other preceding suites passing; only static world shader byte-hash guard failed, 94 renderer units passed. Restored world.wgsl byte-for-byte and moved the terrain mask constant into terrain.wgsl; preserved the original hash expectation. Focused renderer rerun now passes all 95 unit tests including both attachment regressions and the static guard; integrations continue. No runtime shader behavior or acceptance input changed.
- 2026-11-14 12:35 [builder gpt-sol-high] Final uninterrupted make test build PASSES all workspace targets, documentation tests and locked release build, release compilation 32.57s. Final fmt and workspace lint pass; complete renderer suite passes including 95 unit tests. Dumps unchanged; all changed goldens inspected and only terrain-valley additionally refreshed this round. Functional and documentation work complete. BLOCKED only on required coordinator quiet-window reservation and preflight for comparable baseline/after terrain delta at most 1ms and island budgets; no quiet timing or WPO verify pass claimed.
- 2026-11-14 12:40 [orchestrator] quiet window reserved; preflight passed (Context); status changes_requested; resumed for timing
- 2026-11-14 12:39 [runner] settled a builder session that outlived its runner (gpt-sol-high): ok
- 2026-11-14 12:39 [runner] the previous runner stopped mid-build; that round is not counted (5 rounds so far)
- 2026-11-14 12:39 [runner] round 6 started for builder code-hard
- 2026-11-14 12:49 [runner] recovery report: the runner stopped while it was writing; 12 files written, 0 deleted since 11:32; 0 of 5 Verify commands fail
- 2026-11-14 12:50 [builder gpt-sol-high] Recovery read the complete request and confirmed saved final workspace tests and locked release build pass. Fresh quiet-window preflight FAILED: load 6.1235 / 4.8320 / 9.6133, CPU 99.78 percent busy across 32 CPUs. No timed render or build started. Evidence target/terrain-quiet/preflight-initial.txt. Owner instruction requires stopping timing when contention returns; comparable baseline/after terrain delta and island budgets remain pending. Coordinator must reserve a fresh quiet window; WPO verify is not claimed.
- 2026-11-14 12:51 [runner] builder session ran on gpt-sol-high
- 2026-11-14 12:51 [runner] builder reported blocked; a re-evaluation decides whether the block is real
- 2026-11-14 12:51 [runner] re-evaluating: its builder reported itself blocked
- 2026-11-14 12:55 [runner] evaluator session ran on gpt-sol-xhigh
- 2026-11-14 12:55 [runner] re-evaluation decided continue
- 2026-11-14 12:55 [runner] round 7 started for builder code-hard
- 2026-11-14 12:56 [builder gpt-sol-high] Round 7 read the complete request. Functional work is saved passing. Request coordinator reconfirm exclusivity with WP-0061 and settle recovery builds before timing; checking preserved baseline and final executable readiness without builds or renders.
- 2026-11-14 12:58 [builder gpt-sol-high] Coordinator confirmed exclusivity and authorized baseline preparation in window. Exported pinned df276b46ab and started isolated locked release compilation with eight jobs. Added identical timing-only entry points using unchanged nine-shot times function; no timing until builds finish and preflight passes.
- 2026-11-14 12:59 [builder gpt-sol-high] Both pinned baseline and final locked release builds pass. First fresh preflight passes: load 5.5781 / 3.1914 / 6.2632, CPU 0.50 percent busy on 32 CPUs. Alternating timing-only runs started with unchanged shots, settings and times function.
- 2026-11-14 13:03 [builder gpt-sol-high] Quiet baseline/final interleaved timings complete and reproducibly FAIL at most 1ms gate: llvmpipe 31.51/46.32 then 31.89/46.26ms; RTX 1.36/3.34 then 1.37/3.05ms. All four preflights pass at CPU 0.37 to 0.72 percent busy. Recording evidence and checking bounded-round stop with coordinator before renderer changes; acceptance and verify not claimed.
- 2026-11-14 13:05 [builder gpt-sol-high] Performance-only optimization authorized and quiet window released. Added stage timing means and launched reversible full/no-lookup/no-lookup-no-offset probes to separate GPU world lookup from attachment/composite overhead. Production shader is restored in finally; loaded measurements are diagnostic only.
- 2026-11-14 13:12 [builder gpt-sol-high] Cost probes complete and source restored: RTX world mean full 2.708ms, no lookup 1.226ms, no lookup or normal offset 1.204ms; composite 0.284/0.283/0.277ms. Lookup dominates. Testing same-triangle interpolation shortcut with strict grid and triangle containment, preserving full lookup at edges or other triangles. Forced neighbour and rejected side-lookup regression passes in 1.41s; loaded timing probe running.
- 2026-11-14 13:19 [builder gpt-sol-high] Cost breakdown recorded. Lookup dominates RTX world cost by about 1.48ms; offset changes composite by 0.006ms. Same-triangle shortcut and frozen-morph probes show no useful gain and are reverted. No demonstrated route to required roughly 93 percent software overhead reduction remains among bounded candidates; stopping under coordinator instruction with criterion 4 failed. Final format and workspace lint pass; historical diagnostic bytes preserved; restoring production release binary before handoff.
- 2026-11-14 13:20 [builder gpt-sol-high] Final production release build passes after reverting every optimization and diagnostic knockout. Format, workspace lint, six-source historical diagnostic hash check and diff check pass. Round-6 full workspace functional evidence remains unchanged; no repeat suite, island budget or WPO verify pass claimed. Handoff complete with quiet failure, loaded cost breakdown and stop reason; status blocked under coordinator boundary.
- 2026-11-14 13:20 [runner] builder session ran on gpt-sol-high
- 2026-11-14 13:20 [runner] builder reported blocked; a re-evaluation decides whether the block is real
- 2026-11-14 13:20 [runner] re-evaluating: its builder reported itself blocked
- 2026-11-14 13:30 [orchestrator] scope narrowed to the contract correction (decided with Sol; Context); ridge guard re-pinned; lookup to WP-0091
- 2026-11-14 13:25 [runner] evaluator session ran on gpt-sol-xhigh
- 2026-11-14 13:25 [runner] re-evaluation decided revise
- 2026-11-14 13:25 [runner] round 8 started for builder code-hard
- 2026-11-14 13:27 [builder gpt-sol-high] Preserved lookup reproduction patch, all quiet preflights and hashes, cost probes, historical diagnostics and captures under tests/support/wp71-lookup-experiment before extraction. Removed lookup and attachment extensions; retained contract regression; rebased exact diagnostic restoration.
- 2026-11-14 13:28 [builder gpt-sol-high] Contract-only production extraction is complete; SPEC and composite restored byte-for-byte. Retained rendered regression passes and historical hashes check. Fresh serial workspace validation running; golden restoration, full walk and quiet timing remain.
- 2026-11-14 13:28 [runner] builder session ran on gpt-sol-high
- 2026-11-14 13:28 [runner] builder session ended short of review (status in_progress); round not counted; its session is continued
- 2026-11-14 13:28 [runner] round 8 started for builder code-hard
- 2026-11-14 13:30 [builder gpt-sol-high] Resumed round 8: checked extracted shader and six historical diagnostic restoration hashes. Earlier workspace log ends at foliage without completion. Fresh terrain walk now running before valley reference restoration and complete serial validation.
- 2026-11-14 13:30 [builder gpt-sol-high] Round-8 format and workspace lint pass. Workspace tests stopped because the headless executable disappeared before execution, after foliage passed; no full pass claimed. Retrying serially, first restoring the contract-only valley reference.
- 2026-11-14 13:31 [builder gpt-sol-high] A terrain-walk command is also running in this checkout and its sweep removed the debug test executable. Avoiding further sweeping commands until existing renders settle; golden check is running without sweep. Need coordinator-reserved quiet timing only after serial functional validation.
- 2026-11-14 13:32 [builder gpt-sol-high] BLOCKED on concurrent validation in assigned checkout: separate walk_shots_match_goldens test PID 2246760 launcher 2243576 was not started by this continuation. Fresh walk compiled in 25.62s then exited 143 before new report; stale lookup report excluded. Six restoration hashes pass and historical image pairs inspected. Coordinator must settle checkout ownership before serial extraction validation and reserve quiet timing afterward. No process stopped and no acceptance or verify pass claimed.
- 2026-11-14 13:32 [runner] builder session ran on gpt-sol-high
- 2026-11-14 13:32 [runner] builder reported blocked; a re-evaluation decides whether the block is real
- 2026-11-14 13:32 [runner] 3 re-evaluations have not made it converge; handed to the orchestrator
- 2026-11-14 13:33 [builder gpt-sol-high] Fresh terrain golden fixture passes in 111.50s; restored terrain-valley to the fresh contract-only walk capture. Inspected all 17 retained changed golden pairs; no material blur. Waiting for active walk before the serial workspace rerun.
- 2026-11-14 13:37 [runner] round 9 started for builder code-hard
- 2026-11-14 13:38 [builder gpt-sol-high] Round 9 read complete request. Existing serial make test build TARGET_MAX=64 is running in this checkout as PID 2276603; no duplicate sweep or render started. Checking its log before continuing fresh extraction validation. Quiet timing still requires coordinator reservation.
- 2026-11-14 13:39 [builder gpt-sol-high] Inspected all 17 retained changed golden pairs plus scree and ridge before/after: near detail preserved. Ridge guard is approved 15748/10691078; valley remains 116045/71938626. Fresh terrain golden fixture passed in 111.50s after contract-only valley restoration. Historical six-source check and diff check pass. Serial walk is queued behind the exact inherited validation PID; no concurrent sweep.
- 2026-11-14 13:39 [builder gpt-sol-high] Coordinator directs baseline preparation before timing window and stop once functional validation, fresh walk and both release executables are ready. Started pinned df276b46ab export and isolated eight-job locked release preparation; historical quiet evidence is durably preserved. No timing started.
- 2026-11-14 13:46 [builder gpt-sol-high] Both pinned baseline and contract-only locked release timing executables are ready with saved hashes and byte-identical times function. Fresh full workspace headless suite passes all 10 tests in 510.45s; island tests now running. Remaining fresh walk stays serial. Quiet timing has not started.
- 2026-11-14 13:46 [builder gpt-sol-high] Correction to preceding log: the actual headless suite elapsed time is 605.72s, with 10 passed and 0 failed. The prior 510.45s transcription was incorrect.
- 2026-11-14 13:47 [builder gpt-sol-high] Validation wrapper exited 143 but its exact make child PID 2276603 continues; all 10 fresh headless integration tests passed in 605.72s and island replay dump passed so far. Waiting for that child without restarting or sweeping. Full walk was interrupted before completion and remains to rerun.
- 2026-11-14 13:52 [builder gpt-sol-high] Fresh full contract-only walk passes in 241.63s: valley 0.927/0.148 percent, near 100246/71938626; ridge 0.899/0.183, near 15748/10691078; zero between-anchor crawl. The inherited Python runner exited while its make child remained active, so the queued walk overlapped workspace tests without a sweep failure. Now waiting on exact make PID 2276603 before independent street. Shared-load timings are not acceptance.
- 2026-11-14 14:12 [builder gpt-sol-high] Fresh serial complete workspace tests, documentation tests and locked release build PASS; release compilation 41.03s. Pinned dumps and all retained goldens pass. Final full terrain walk now runs alone. Coordinator: reserve next quiet alternating baseline/contract-only timing window shared with WP-0061 after these functional reports; no current reservation assumed.
- 2026-11-14 14:12 [builder gpt-sol-high] Near shots, all 17 retained changed goldens and restored contract-only terrain-valley inspected and named with reasons in Handoff; complete fresh workspace run verifies pinned dumps unchanged. Functional walk and street still next, then reserved timing and WPO gate.
- 2026-11-14 14:13 [builder gpt-sol-high] Fresh extraction functional validation complete: format check, workspace lint, complete workspace targets and docs, locked release build, full terrain walk, independent street report and pinned dumps pass. Durable evidence saved under tests/support/wp71-contract-validation; docs and Handoff distinguish contract-only results from rejected lookup. Both locked release timing executables and identical harness hashes are prepared. Ready for quiet timing; stopping as coordinator requested, blocked only on its reserved exclusive window and fresh preflights. Quiet at-most-1ms gate and WPO verify remain pending.
- 2026-11-14 14:14 [runner] builder session ran on gpt-sol-high
- 2026-11-14 14:14 [runner] builder reported blocked; a re-evaluation decides whether the block is real
- 2026-11-14 14:14 [runner] re-evaluating: its builder reported itself blocked
- 2026-11-14 14:18 [runner] evaluator session ran on gpt-sol-xhigh
- 2026-11-14 14:18 [runner] re-evaluation decided continue
- 2026-11-14 14:18 [runner] round 10 started for builder code-hard
- 2026-11-14 14:19 [builder gpt-sol-high] Round 10 read complete request. Contract-only functional validation is already complete; no unchanged experiments repeated. Coordinator: please record renewed exclusive quiet window shared with WP-0061 before the four alternating prepared baseline/contract-only runs. Checking readiness only; no build or render started.
- 2026-11-14 14:19 [builder gpt-sol-high] Stale round-8 session resumed by background completion notices after rounds 9 and 10 already took over. Confirmed current round-9 functional handoff and round-10 timing ownership. Stopped only redundant launcher PID 2851028 and exact descendants before its extra baseline build; no current-owner process touched. No documentation overwritten by stale record script (it failed before editing). Additional serial walk passed in 334.07s with identical counts, log terrain-round8-walk-final.txt; current owner should retain round-9 evidence and perform timing. This stale session now stops all writes and commands.
- 2026-11-14 14:19 [builder gpt-sol-high] Round 10 stopped at the existing coordinator boundary: renewed exclusive quiet reservation is not recorded. Read complete request and current WP; no build or render started and no unchanged functional work repeated. Diff check passes. Status blocked only on scheduling; coordinator must record exclusivity with WP-0061 before four alternating prepared timing runs and subsequent WPO verify.
- 2026-11-14 14:20 [runner] builder session ran on gpt-sol-high
- 2026-11-14 14:20 [runner] builder reported blocked; a re-evaluation decides whether the block is real
- 2026-11-14 14:20 [runner] re-evaluating: its builder reported itself blocked
- 2026-11-14 14:25 [runner] evaluator session ran on gpt-sol-xhigh
- 2026-11-14 14:25 [runner] re-evaluation decided revise
- 2026-11-14 14:25 [runner] round 11 started for builder code-hard
- 2026-11-14 14:26 [builder gpt-sol-high] Round 11 read the entire request and checked current WP and coordinator inbox. Renewed exclusive quiet-window reservation and preflight remain absent; the latest delivered instruction still requires stopping after preparation. Status blocked on coordinator scheduling. No builds, renders, repeated functional checks or timing started. Coordinator must confirm exclusivity with WP-0061 and other engine/game lanes, settle stale continuations and record reservation before another dispatch. Quiet timing and WPO verify remain pending; round-9 evidence retained.
- 2026-11-14 14:27 [runner] builder session ran on gpt-sol-high
- 2026-11-14 14:27 [runner] builder reported blocked; a re-evaluation decides whether the block is real
- 2026-11-14 14:27 [runner] re-evaluating: its builder reported itself blocked
- 2026-11-14 14:30 [evaluator gpt-sol-xhigh] Re-evaluation after round 11: the builder stop is supported by the current WP and latest delivered coordinator instruction. Round-9 functional logs and both prepared executable hashes check; no renewed reservation is recorded. Coordinator action before any next builder dispatch: hold WP-0061 and all other engine/game builds and renders, settle stale continuations, record exclusivity and a fresh preflight in WP Context, then resume the prepared four-run timing sequence. Do not dispatch another scheduling-only builder/evaluator round. The at-most-1-ms criterion and WPO verify remain pending; no capability escalation, new design decision or repeated functional run is needed.
- 2026-11-14 14:31 [runner] evaluator session ran on gpt-sol-xhigh
- 2026-11-14 14:31 [runner] re-evaluation decided continue
- 2026-11-14 14:31 [runner] round 12 started for builder code-hard
- 2026-11-14 14:32 [builder gpt-sol-high] Round 12 read the entire request and checked current WP and coordinator inbox. No renewed exclusive reservation or preflight is recorded; latest delivered coordinator instruction still requires stopping after preparation. Status blocked on coordinator scheduling; no builds, renders, functional reruns or timings started. Coordinator must confirm exclusivity with WP-0061 and other engine/game lanes, settle stale continuations and record reservation before another dispatch. Quiet timing and WPO verify remain pending; round-9 evidence retained. Diff check passes.
- 2026-11-14 14:32 [runner] builder session ran on gpt-sol-high
- 2026-11-14 14:32 [runner] builder reported blocked; a re-evaluation decides whether the block is real
- 2026-11-14 14:32 [runner] 3 re-evaluations have not made it converge; handed to the orchestrator
- 2026-11-14 14:46 [orchestrator] quiet window 2 reserved; preflight passed (Context); status changes_requested; resumed for timing
- 2026-11-14 14:45 [runner] round 13 started for builder code-hard
- 2026-11-14 14:47 [builder gpt-sol-high] Round 13 read the complete request. Quiet window 2 is recorded; checking prepared hashes before alternating baseline and contract-only timing with fresh per-run preflights. No builds or unrelated renders started.
- 2026-11-14 14:47 [runner] builder session ran on gpt-sol-high
- 2026-11-14 14:47 [runner] builder session ended short of review (status in_progress); round not counted; its session is continued
- 2026-11-14 14:47 [runner] round 13 started for builder code-hard
- 2026-11-14 14:48 [builder gpt-sol-high] First quiet baseline run passes: lavapipe median 32.25 ms, RTX 1.36 ms; fresh CPU 0.31 percent, load 0.19/2.10/18.23. Prepared executable and harness hashes verified. Next contract-only run with its own preflight.
- 2026-11-14 14:49 [builder gpt-sol-high] First quiet pair measures baseline/contract-only 32.25/34.00 ms lavapipe and 1.36/1.39 ms RTX. Software delta +1.75 ms exceeds unchanged 1 ms gate; RTX +0.03 ms passes. Completing required second alternating pair before reporting outcome.
- 2026-11-14 14:50 [builder gpt-sol-high] Prepared executable and identical harness hashes verified. Quiet baseline/contract pair 1 records lavapipe 32.25 to 34.00ms (+1.75ms), RTX 1.36 to 1.39ms (+0.03ms). Both preflights pass. Second baseline completes at 31.84ms software and 1.35ms RTX; final paired run now underway. Criterion 4 not yet passed.
- 2026-11-14 14:50 [builder gpt-sol-high] Round 13 stopped at rejected third preflight: CPU busy 12.49 percent, load 1.688/2.254/16.265; no third render started. First pair software delta +1.75 ms fails 1 ms gate, RTX +0.03 ms. Preserved original contract-only timing logs, three preflights and checked hashes in tests/support/wp71-contract-validation/quiet-round13; updated terrain/stability tables and Handoff. Status blocked on coordinator rescheduling; second pair and WPO verify pending. No load loop, builds, unrelated renders or production changes.
- 2026-11-14 14:51 [builder gpt-sol-high] Concurrent continuation conflict discovered: another same-session continuation overwrote third preflight with contention rejection while this continuation had run baseline 2 after its own passing preflight (CPU 0.28 percent). Baseline 2 and after 2 are excluded from acceptance because timing ownership and preflight evidence conflicted. Stopped own exact timing child PID 2999625 if still active. First pair remains +1.75ms software and +0.03ms RTX. Keep blocked scheduling handoff; no WPO verify or further timings started.
- 2026-11-14 14:51 [runner] builder session ran on gpt-sol-high
- 2026-11-14 14:51 [runner] builder reported blocked; a re-evaluation decides whether the block is real
- 2026-11-14 14:51 [runner] re-evaluating: its builder reported itself blocked
- 2026-11-14 14:57 [runner] evaluator session ran on gpt-sol-xhigh
- 2026-11-14 14:57 [runner] re-evaluation decided revise
- 2026-11-14 14:57 [runner] round 14 started for builder code-hard
- 2026-11-14 14:59 [builder gpt-sol-high] Round 14 read the complete request and checked current WP and coordinator inbox. BLOCKED on the explicit execution-owner prerequisite: no recorded settlement of both round-13 continuations and child commands, end of window 2, or single execution owner. No builds, renders, knockouts or unchanged validation repeated. First valid software pair still fails +1.75ms; second pair excluded. Coordinator must record ownership and window transition before cost attribution; this is not another timing-only scheduling request. Updated Handoff; quiet performance acceptance and WPO verify remain pending.
- 2026-11-14 14:59 [runner] builder session ran on gpt-sol-high
- 2026-11-14 14:59 [runner] builder reported blocked; a re-evaluation decides whether the block is real
- 2026-11-14 14:59 [runner] re-evaluating: its builder reported itself blocked
- 2026-11-14 15:03 [runner] evaluator session ran on gpt-sol-xhigh
- 2026-11-14 15:03 [runner] re-evaluation decided continue
- 2026-11-14 15:03 [runner] round 15 started for builder code-hard
- 2026-11-14 15:04 [builder gpt-sol-high] Round 15 read the complete request and checked current WP and coordinator inbox. Execution-owner prerequisite remains unrecorded: settle overlapping round-13 continuations and child commands, end window 2 and assign one owner before cost attribution. Status blocked; no builds, renders, knockouts or unchanged validation repeated. Recorded real-progress heartbeat; updated Handoff. Saved valid lavapipe delta remains +1.75ms; conflicting second pair excluded; WPO verify pending. Do not redispatch another prerequisite-only builder round.
- 2026-11-14 15:04 [runner] builder session ran on gpt-sol-high
- 2026-11-14 15:04 [runner] builder reported blocked; a re-evaluation decides whether the block is real
- 2026-11-14 15:04 [runner] re-evaluating: its builder reported itself blocked
- 2026-11-14 15:09 [evaluator gpt-sol-xhigh] Re-evaluation after round 15: continue only after coordinator settlement, not immediate builder redispatch. Current WP and delivered inbox still lack settlement of both round-13 continuations and exact child commands, closure of window 2, and a sole execution owner. Record those before dispatching contract-only cost attribution outside acceptance timing. Builder stop is supported; no capability escalation, new spec decision or repeated functional suite is indicated. First valid lavapipe pair still fails criterion 4 by +1.75 ms; conflicting second pair excluded. Prepared executable hashes and six historical checks pass; saved workspace and valley/ridge evidence remain valid. After attribution and any revalidation, reserve a new exclusive two-pair timing window, then run WPO verify outside it. Only the evaluation entry was directly edited; protected sections and 797 other workspace files checked unchanged; git diff --check passes.
- 2026-11-14 15:09 [runner] evaluator session ran on gpt-sol-xhigh
- 2026-11-14 15:09 [runner] re-evaluation decided continue
- 2026-11-14 15:09 [runner] round 16 started for builder code-hard
- 2026-11-14 15:11 [builder gpt-sol-high] Round 16 read complete request and checked current WP and delivered inbox. BLOCKED: coordinator settlement of overlapping round-13 continuations and child commands, closure of window 2 and sole execution owner remain unrecorded. Recorded progress heartbeat and updated Handoff. No builds, renders, diagnostics or repeated validation started. Valid lavapipe delta remains +1.75ms; conflicting second pair excluded; WPO verify pending. Coordinator must satisfy prerequisite before redispatch.
- 2026-11-14 15:11 [runner] builder session ran on gpt-sol-high
- 2026-11-14 15:11 [runner] builder reported blocked; a re-evaluation decides whether the block is real
- 2026-11-14 15:11 [runner] 3 re-evaluations have not made it converge; handed to the orchestrator
- 2026-11-14 15:13 [orchestrator] round-13 overlap settled, window 2 continues, next builder session is sole owner (Context); status changes_requested; resumed
- 2026-11-14 15:12 [runner] round 17 started for builder code-hard
- 2026-11-14 15:13 [builder gpt-sol-high] Round 17 read complete context and relevant SPEC. Coordinator settlement authorizes this session as sole execution owner in continuing window 2. Running two additional alternating pairs with prepared binaries and separate per-run evidence; no builds or unrelated renders.
- 2026-11-14 15:15 [builder gpt-sol-high] Round 17 additional pair 1 completes with passing preflights: lavapipe 32.39 to 32.74 ms (+0.35 ms), RTX 1.36 to 1.40 ms (+0.04 ms). Earlier valid +1.75 ms software failure retained. Next additional alternating pair; no build or production change.
- 2026-11-14 15:17 [builder gpt-sol-high] Round 17 completed both additional alternating pairs under sole ownership with four passing fresh preflights and checked round-9 executable/harness hashes. All three valid lavapipe deltas: +1.75, +0.35, +0.68 ms; RTX: +0.03, +0.04, +0.04 ms. Earlier software failure retained; conflicting round-13 pair excluded. New pairs individually meet 1ms gate; no unconditional acceptance claim. Durable logs/preflights/hashes in tests/support/wp71-contract-validation/quiet-round17; terrain/stability docs and Handoff updated; diff check passes. No production edits, builds, unrelated renders or running timing children remain. Stopping per 15:13 coordinator settlement; WPO verify pending outside window, coordinator must release timing interval before further work.
- 2026-11-14 15:18 [runner] builder session ran on gpt-sol-high
- 2026-11-14 15:18 [runner] builder session ended short of review (status in_progress); round not counted; its session is continued
- 2026-11-14 15:18 [runner] round 17 started for builder code-hard
- 2026-11-14 15:19 [builder gpt-sol-high] Round-17 continuation read complete request and checked current Context, inbox and four preserved timing logs and preflights. Requested timing sequence already complete: valid lavapipe deltas +1.75,+0.35,+0.68ms; RTX +0.03,+0.04,+0.04ms. No later release of window 2 is recorded. Status blocked under coordinator instruction to log and stop after timing; coordinator must release interval and direct next action on retained failure before outside-window WPO verify. No builds, renders or repeated measurements started; diff check passes.
- 2026-11-14 15:20 [runner] builder session ran on gpt-sol-high
- 2026-11-14 15:20 [runner] builder reported blocked; a re-evaluation decides whether the block is real
- 2026-11-14 15:20 [runner] re-evaluating: its builder reported itself blocked
- 2026-11-14 15:25 [runner] evaluator session ran on gpt-sol-xhigh
- 2026-11-14 15:25 [runner] re-evaluation decided revise
- 2026-11-14 15:25 [runner] round 18 started for builder code-hard
- 2026-11-14 15:26 [builder gpt-sol-high] Round 18 read complete request and checked current WP Context, Steps and delivered inbox. BLOCKED: window 2 release, predecessor timing-child settlement and sole owner for outside-window cost attribution remain unrecorded. Recorded real-progress heartbeat and Handoff; no builds, renders, diagnostics or unchanged validation repeated. All valid deltas retained including +1.75ms lavapipe failure; conflicting round-13 pair excluded. Coordinator must record prerequisite before redispatch; WPO verify remains pending.
- 2026-11-14 15:27 [runner] builder session ran on gpt-sol-high
- 2026-11-14 15:27 [runner] builder reported blocked; a re-evaluation decides whether the block is real
- 2026-11-14 15:27 [runner] re-evaluating: its builder reported itself blocked
- 2026-11-14 15:31 [runner] evaluator session ran on gpt-sol-xhigh
- 2026-11-14 15:31 [runner] re-evaluation decided continue
- 2026-11-14 15:31 [runner] round 19 started for builder code-hard
- 2026-11-14 15:33 [builder gpt-sol-high] Round 19 read complete 2008-line request and checked current Context, Steps and delivered inbox. BLOCKED: window 2 release, predecessor timing-child settlement and sole cost-attribution owner remain unrecorded. Heartbeat and Handoff recorded; no builds, renders, diagnostics or repeated validation started. All valid pairs retained including +1.75ms lavapipe failure; WPO verify pending. Coordinator must record transition before redispatch; do not dispatch another prerequisite-only round.
- 2026-11-14 15:33 [runner] builder session ran on gpt-sol-high
- 2026-11-14 15:33 [runner] builder reported blocked; a re-evaluation decides whether the block is real
- 2026-11-14 15:33 [runner] re-evaluating: its builder reported itself blocked
- 2026-11-14 15:37 [runner] evaluator session ran on gpt-sol-xhigh
- 2026-11-14 15:37 [runner] re-evaluation decided continue
- 2026-11-14 15:37 [runner] round 20 started for builder code-hard
- 2026-11-14 15:40 [orchestrator] window 2 closed; criterion 4 unresolved (decided with Sol); attribute the +1.75 ms pair, pre-declare a confirmation rule, WPO verify outside the window (Context); status changes_requested
- 2026-11-14 15:39 [builder gpt-sol-high] Round 20 read complete 2089-line request and found newer 15:40 coordinator closure in current WP. This session is sole owner outside timing; no new measurements authorized. Analyzing all three valid saved pairs and declaring confirmation rule before required WPO verify. First +1.75ms failure remains unresolved.
- 2026-11-14 15:40 [builder gpt-sol-high] Round 20 analyzed all valid contract timing logs: first after median moves most; aggregate harness saved no per-shot samples, so no shot attribution or outlier exclusion is supported. Recorded three-pair every-pair <=1ms confirmation rule before new measurement. No production change or timing. Running WPO verify under 15:40 authorization; criterion 4 unresolved and merge must wait.
- 2026-11-14 15:56 [builder gpt-sol-high] Round 20 WPO verify PASSED and set review: lint, complete renderer tests, full terrain walk 464.19s, format and Clippy. Fresh valley/ridge exact counts and zero between-anchor crawl match round9. Post-fixer six historical checks and both archived patch parse checks pass. Documented saved-data attribution limits and prospective every-pair three-pair confirmation rule. Criterion4 unresolved; merge waits. No new acceptance timing or production change.
- 2026-11-14 15:56 [runner] builder session ran on gpt-sol-high
- 2026-11-14 15:56 [runner] check scope: whole workspace: Makefile belongs to no package
- 2026-11-14 16:10 [runner] independent review: routes of gpt models are left out (the builder's)
- 2026-11-14 16:15 [runner] reviewer session ran on claude-opus-high
- 2026-11-14 16:15 [runner] review 1 requested changes: R1-F1, R1-F2
- 2026-11-14 16:15 [runner] round 21 started for builder code-hard
- 2026-11-14 16:17 [builder gpt-sol-high] Round 21 read full request and newer 16:20/16:22 coordinator decisions. Archiving historical diagnosis against df276b46ab, removing live-tree diagnostic entry points, and slimming evidence before confirmation scheduling. R1-F1 remains open; no new timings authorized.
- 2026-11-14 16:19 [builder gpt-sol-high] Round 21 fixed R1-F2 with a pinned-export diagnosis patch and no live-tree swaps. Both archives apply; seven diagnosis files match exact original bytes. Slimmed evidence to 508KiB, corrected current terrain/stability guards, preserved raw backup under target/wp71-round21-evidence. Prepared binaries and harness hashes still match. R1-F1 remains open: coordinator must reserve confirmation window shared with WP-0061; accepted rule is three pairs, every pair <=1ms on both adapters. No new timing run. Running required WPO verify.
- 2026-11-14 16:20 [builder gpt-sol-high] Round 21 WPO verify exits 1 before checks because R1-F1 is unanswered; R1-F2 is recorded fixed. Status blocked on coordinator-reserved quiet confirmation window, not implementation. Three fresh alternating pairs on both adapters remain under the accepted every-pair <=1ms rule. Prepared hashes verified; no running child, build or render. Archive checks and diff check pass. Coordinator must record reservation shared with WP-0061 before redispatch.
- 2026-11-14 16:20 [runner] builder session ran on gpt-sol-high
- 2026-11-14 16:20 [runner] builder reported blocked; a re-evaluation decides whether the block is real
- 2026-11-14 16:20 [runner] 3 re-evaluations have not made it converge; handed to the orchestrator
- 2026-11-15 05:53 [orchestrator] quiet window 3 reserved; preflight passed (Context); status changes_requested; resumed for the confirmation pairs
- 2026-11-15 05:52 [runner] round 22 started for builder code-hard
- 2026-11-15 05:54 [builder gpt-sol-high] Round 22 read full request and confirmed window 3 reservation and sole ownership. Starting three fresh confirmation pairs with checked prepared binaries and harness; separate raw evidence under target/wp71-confirmation-round22, fresh preflight before every run, no builds or unrelated renders.
- 2026-11-15 06:01 [builder gpt-sol-high] Round 22 completed all three confirmation pairs under sole window-3 ownership with six passing fresh preflights and unchanged checked binaries/harness. Lavapipe deltas +1.13,+1.14,+0.48ms; RTX +0.04,+0.03,+0.05ms. Criterion 4 FAILS accepted every-pair <=1ms rule; R1-F1 remains open and WP must not merge. All evidence retained in compact support REPORT.md and raw target/wp71-confirmation-round22. All timing children exited; no builds or production changes. Diff check passes. Stopped per coordinator instruction; status blocked at explicit stop boundary pending window closure and direction on performance failure. WPO verify not run inside timing interval.
- 2026-11-15 06:01 [runner] builder session ran on gpt-sol-high
- 2026-11-15 06:01 [runner] builder reported blocked; a re-evaluation decides whether the block is real
- 2026-11-15 06:01 [runner] re-evaluating: its builder reported itself blocked
- 2026-11-15 06:08 [runner] evaluator session ran on gpt-sol-xhigh after fallbacks (agy-opus-5.5-high: session_error ())
- 2026-11-15 06:08 [runner] re-evaluation decided revise
- 2026-11-15 06:08 [runner] round 23 started for builder code-hard
- 2026-11-15 06:10 [builder gpt-sol-high] Round 23 read complete 2370-line request and checked current Context, Steps and delivered inbox. BLOCKED: window 3 closure, predecessor-command settlement, sole attribution owner and explicit diagnostic timing interval remain unrecorded. Recorded real-progress heartbeat and Handoff. No builds, renders, knockouts, timing or unchanged validation started. Criterion 4 still fails confirmation on lavapipe +1.13/+1.14/+0.48ms; R1-F1 remains open and R1-F2 archive fix retained. Coordinator must record prerequisite before redispatch; do not dispatch another prerequisite-only round. WPO verify not repeated inside unclosed interval with blocking finding unanswered.
- 2026-11-15 06:10 [runner] builder session ran on gpt-sol-high
- 2026-11-15 06:10 [runner] builder reported blocked; a re-evaluation decides whether the block is real
- 2026-11-15 06:10 [runner] re-evaluating: its builder reported itself blocked
- 2026-11-15 06:16 [runner] evaluator session ran on gpt-sol-xhigh
- 2026-11-15 06:16 [runner] re-evaluation decided continue
- 2026-11-15 06:16 [runner] round 24 started for builder code-hard
- 2026-11-15 06:17 [builder gpt-sol-high] Round 24 read complete 2468-line request and checked current Context, Steps and main-checkout delivered inbox. BLOCKED: window 3 closure, predecessor-command settlement, sole attribution owner and explicit diagnostic timing authorization remain unrecorded. Heartbeat and Handoff recorded; diff check passes. No builds, renders, diagnostics, timings or unchanged validation started. Criterion 4 still fails lavapipe confirmation +1.13/+1.14/+0.48ms; R1-F1 remains open and R1-F2 archive fix retained. Coordinator must record prerequisite before redispatch; do not dispatch another prerequisite-only round. WPO verify not repeated in unclosed interval with blocking finding unanswered.
- 2026-11-15 06:18 [runner] builder session ran on gpt-sol-high
- 2026-11-15 06:18 [runner] builder reported blocked; a re-evaluation decides whether the block is real
- 2026-11-15 06:18 [runner] re-evaluating: its builder reported itself blocked
- 2026-11-15 06:22 [runner] evaluator session ran on gpt-sol-xhigh after fallbacks (agy-opus-5.5-high: session_error ())
- 2026-11-15 06:22 [runner] re-evaluation decided continue
- 2026-11-15 06:22 [runner] round 25 started for builder code-hard
- 2026-11-15 06:24 [builder gpt-sol-high] Round 25 read complete 2552-line request and checked current Context, Steps and main-checkout inbox. BLOCKED: window 3 closure, predecessor-command settlement, sole attribution owner and diagnostic timing authorization remain unrecorded. Heartbeat and Handoff recorded. No builds, renders, diagnostics, timings or unchanged validation started. Criterion 4 still fails lavapipe +1.13/+1.14/+0.48ms; R1-F1 remains open, R1-F2 archive fix retained. Coordinator must record prerequisite before redispatch; do not dispatch another prerequisite-only round. WPO verify not repeated inside unclosed interval with blocking finding unanswered.
- 2026-11-15 06:24 [runner] builder session ran on gpt-sol-high
- 2026-11-15 06:24 [runner] builder reported blocked; a re-evaluation decides whether the block is real
- 2026-11-15 06:24 [runner] 3 re-evaluations have not made it converge; handed to the orchestrator
- 2026-11-15 06:35 [orchestrator] window 3 closed; criterion 4 failed; one bounded attribution-led optimisation round authorized, decided with Sol (Context); status changes_requested
- 2026-11-15 06:27 [runner] round 26 started for builder code-hard
- 2026-11-15 06:28 [builder gpt-sol-high] Round 26 read complete request including truncated spans; 06:35 coordinator decision closes window 3 and authorizes sole-owner bounded diagnostic attribution. Preparing shot/frame/pass harness before diagnostic comparisons; criterion 4 remains failed and no acceptance rerun is planned.
- 2026-11-15 06:31 [builder gpt-sol-high] Diagnostic builds completed for old and corrected terrain producers; original shader restored. Running serial full-look then SSAO-off comparisons on both adapters with shot/frame/pass identities. Diagnostic binaries are separate under target/wp71-attribution26; no acceptance result claimed.
- 2026-11-15 06:35 [builder gpt-sol-high] Four diagnostic comparisons complete, 180 frame records per adapter each. RTX composite mean delta falls from +0.048ms full look to +0.008ms SSAO-off; software full run is contaminated by strong variance, SSAO-off median delta +0.417ms and world mean +0.158ms. Testing fixed-index SSAO expansion as one formula-preserving candidate; original sources restored after build.
- 2026-11-15 06:39 [builder gpt-sol-high] Bounded round complete: full/SSAO-off per-shot diagnostics and fixed-index candidate/control all measured; candidate regresses +12.281ms software and +0.218ms RTX and is rejected. Production shaders restored; times functions unchanged; format/lint and diff checks pass. Compact attribution evidence, README target and Try it/Handoff retained. BLOCKED at 06:35 coordinator stop boundary for exception or further-work decision; criterion 4 fails and R1-F1 stays open. No acceptance retry or production optimization retained.
- 2026-11-15 06:40 [builder gpt-sol-high] Final WPO verify exits 1 before checks on unanswered BLOCKING R1-F1; exact result added to Handoff. No candidate retained, all timing children exited, final diff check passes. Status blocked at authorized bounded-round stop; coordinator decision required.
- 2026-11-15 06:40 [runner] builder session ran on gpt-sol-high
- 2026-11-15 06:40 [runner] builder reported blocked; a re-evaluation decides whether the block is real
- 2026-11-15 06:40 [runner] re-evaluating: its builder reported itself blocked
- 2026-11-15 06:48 [runner] evaluator session ran on gpt-sol-xhigh
- 2026-11-15 06:48 [runner] re-evaluation decided revise
- 2026-11-15 06:48 [runner] round 27 started for builder code-hard
- 2026-11-15 06:50 [builder gpt-sol-high] Round 27 read complete 2712-line request and checked current Context, Steps and main-checkout inbox. BLOCKED: renewed diagnostic authorization, predecessor-command settlement, sole owner and quiet diagnostic reservation remain unrecorded after round26 consumed its bounded authorization. Heartbeat and Handoff recorded. No builds, renders, knockouts, timings or unchanged checks started. Criterion4 still fails lavapipe +1.13/+1.14/+0.48ms; R1-F1 open, R1-F2 fixed answer retained. Coordinator must satisfy prerequisite before redispatch; do not dispatch another prerequisite-only round. WPO verify not repeated on the unchanged unanswered blocker.
- 2026-11-15 06:50 [runner] builder session ran on gpt-sol-high
- 2026-11-15 06:50 [runner] builder reported blocked; a re-evaluation decides whether the block is real
- 2026-11-15 06:50 [runner] re-evaluating: its builder reported itself blocked
- 2026-11-15 06:56 [runner] evaluator session ran on gpt-sol-xhigh after fallbacks (agy-opus-5.5-high: session_error ())
- 2026-11-15 06:56 [runner] re-evaluation decided continue
- 2026-11-15 06:56 [runner] round 28 started for builder code-hard
- 2026-11-15 06:58 [builder gpt-sol-high] Round 28 read complete 2803-line request and checked current Context, Steps and main-checkout inbox. BLOCKED: renewed diagnostic authorization, predecessor-command settlement, sole owner and quiet diagnostic reservation remain unrecorded after round26 consumed its bounded authorization. Heartbeat and Handoff recorded. No builds, renders, knockouts, timings or unchanged validation started. Criterion4 still fails lavapipe +1.13/+1.14/+0.48ms; R1-F1 remains open and R1-F2 fixed answer retained. Coordinator must satisfy prerequisite before redispatch; do not dispatch another prerequisite-only round. WPO verify not repeated on unchanged unanswered blocker.
- 2026-11-15 06:58 [runner] builder session ran on gpt-sol-high
- 2026-11-15 06:58 [runner] builder reported blocked; a re-evaluation decides whether the block is real
- 2026-11-15 06:58 [runner] re-evaluating: its builder reported itself blocked
- 2026-11-15 07:03 [runner] evaluator session ran on gpt-sol-xhigh
- 2026-11-15 07:03 [runner] re-evaluation decided continue
- 2026-11-15 07:03 [runner] round 29 started for builder code-hard
- 2026-11-15 07:04 [builder gpt-sol-high] Round 29 read complete 2899-line request and checked current Context, Steps and main-checkout inbox. BLOCKED: renewed diagnostic authorization, predecessor-command settlement, sole owner and quiet diagnostic reservation remain unrecorded after round26 consumed its bounded authorization. Heartbeat and Handoff recorded. No builds, renders, knockouts, timings or unchanged validation ran. Criterion4 still fails lavapipe +1.13/+1.14/+0.48ms; R1-F1 remains open and R1-F2 fixed answer retained. Coordinator must satisfy prerequisites before redispatch; do not dispatch another prerequisite-only round. WPO verify not repeated on unchanged unanswered blocker.
- 2026-11-15 07:05 [runner] builder session ran on gpt-sol-high
- 2026-11-15 07:05 [runner] builder reported blocked; a re-evaluation decides whether the block is real
- 2026-11-15 07:05 [runner] 3 re-evaluations have not made it converge; handed to the orchestrator
- 2026-11-15 07:15 [orchestrator] criterion 4 exception granted for lavapipe, decided with Sol (Context); answer R1-F1 as accepted; verify and review; status changes_requested
- 2026-11-15 07:07 [runner] round 30 started for builder code-hard
- 2026-11-15 07:09 [builder gpt-sol-high] Round 30 read complete request. Applied 07:15 lavapipe exception disposition; R1-F1 answered accepted exception and all findings answered. Preserved failed software timings and unresolved attribution, RTX passing confirmation and R1-F2 fix. Current docs, report, Steps and Handoff updated; no production change or further timing. Running required fresh WPO verify.
- 2026-11-15 07:14 [builder gpt-sol-high] Fresh WPO verification has passed workspace lint and the complete renderer test and doc suites. Full terrain walk is now running; no production edits or new acceptance timing. Exception evidence and finding response retained.
- 2026-11-15 07:19 [builder gpt-sol-high] Round 30 WPO verify PASSED and set review: lint, complete renderer tests and docs, full terrain walk 261.19s, format check and workspace Clippy. Exact valley/ridge counts match; zero between-anchor crawl. Accepted lavapipe exception recorded for R1-F1, software failures and unresolved attribution preserved; RTX gate passes. Post-fixer archived diagnosis patch parses and diff check passes. Final Handoff records evidence reuse and limitations; no production change or new acceptance timing.
- 2026-11-15 07:19 [runner] builder session ran on gpt-sol-high
- 2026-11-15 07:19 [runner] verification skipped: the builder's wpo verify passed on this tree (only the WP file changed since)
- 2026-11-15 07:19 [runner] independent review: routes of gpt models are left out (the builder's)
- 2026-11-15 07:41 [runner] reviewer session ran on claude-opus-high after fallbacks (agy-opus-5.5-high: session_error ())
- 2026-11-15 07:41 [runner] reviewer gave no verdict; left in review for a human

- 2026-11-15 07:45 [orchestrator] review 2 gave no verdict; its confirmed doc-deletion finding and small items recorded in Context; status changes_requested
- 2026-11-15 07:42 [runner] round 31 started for builder code-hard
- 2026-11-15 07:44 [builder gpt-sol-high] Round 31 restored original terrain overview, relief image and stability setup before attachment sections. Corrected exception wording and removed stale mip probe, Make target and turn capture. Diff check passes; no production or timing change. Running fresh WPO verify.
- 2026-11-15 07:49 [builder gpt-sol-high] Round 31 fresh verification passed workspace lint and complete renderer test and doc suites. Terrain walk remains in progress; no new performance measurement or production edit.
- 2026-11-15 07:54 [builder gpt-sol-high] Round 31 WPO verify PASSED and set review: lint, complete renderer tests and docs, terrain walk 258.91s, format check and workspace Clippy. Valley/ridge and exact near counts unchanged; zero between-anchor crawl. Restored doc introductions, corrected exception wording and removed stale probe/capture. Post-check diff and archived patch parse pass. No new acceptance timing or production change.
- 2026-11-15 07:54 [runner] builder session ran on gpt-sol-high
- 2026-11-15 07:54 [runner] verification skipped: the builder's wpo verify passed on this tree (only the WP file changed since)
- 2026-11-15 07:54 [runner] independent review: routes of gpt models are left out (the builder's)
- 2026-11-15 07:59 [runner] reviewer session ran on claude-opus-high after fallbacks (agy-opus-5.5-high: session_error ())
- 2026-11-15 07:59 [runner] verified and review passed; done

## Re-evaluation
### After round 1 (gpt-sol-xhigh, 2026-11-13 20:58)
Revised WP-0071 to test and correct the terrain/composite buffer-format mismatch before considering spec changes. Its effect on shimmer remains unmeasured.

All acceptance criteria remain unchanged. `git diff --check` passed; rendering tests were not rerun.

DECISION: revise

### After round 2 (gpt-sol-xhigh, 2026-11-13)

The round-1 diagnostic prerequisite has been completed. Inspected the
renderer/test diffs against SPEC 7.6, 7.8, 7.11 and 8.6, and checked the
saved probe, full-walk and validation logs. The attachment-format repair
and its rendered regression are retained. The full walk still fails street
crawl/shimmer (3.172% / 1.220%) and ridge near shimmer (15748 versus the
pinned 15457 / 10691078). No acceptance criterion is being relaxed.

Unlike round 1, the evidence now separates material response, carried
attributes, sun shadows and SSAO. Using the actual triangle-plane normal
alone still fails (street 2.9412% / 0.9428%); full-look wide-map bias
saturates at about 0.542% shimmer, and fully averaged wide materials still
give 2.4772% / 0.5096%. Repeating those unchanged sweeps is unsupported.
The matched-centre probe reports 10820 changed normal encodings among
19706 pairs, but keys positions at half precision and was removed after
measurement. This supports investigating reconstruction; it does not prove
exact texel identity, the necessity of a unique replacement, or that the
proposed replacement will pass.

The requested next experiment changes an explicit requirement: SPEC 7.11
says attributes are carried to the centre "along the triangle's plane by
the screen derivatives". The Context also explicitly withholds approval
for replacing that reconstruction. The WP therefore supports the builder's
request for a user decision; another implementation round cannot authorize
that change. Recommend approving a bounded prototype that resolves position,
normal, weights and macro variation from the triangle containing the primary
texel centre, without colour history, while retaining the anchored canvas,
full specified look and every existing acceptance guard. If approved, keep
a reproducible identity regression recording exact texel/projection/mip and
source triangle identifiers, and check the composite's reconstructed point
against the shaded centre before claiming stability.

The requested approval covers evaluating this alternative; passing is not promised.
Full workspace validation after the golden refresh and quiet baseline/after
timings remain pending. Existing logs support lint, release build, renderer
tests and the pinned dump passing; they do not support a complete workspace
pass. No rendering inputs changed during this evaluation, so those expensive
runs were not repeated. `git diff --check` passes. SPEC, code, goldens, Goal,
criteria and Review were not edited by this evaluation; the question was
recorded through `wpo log`.

DECISION: needs-user Approve a SPEC 7.11 prototype resolving terrain shading attributes from the triangle containing the primary texel centre instead of extrapolating from the pixel's triangle, with no colour history and all acceptance criteria unchanged?
### After round 2 (gpt-sol-xhigh, 2026-11-13 21:54)
Marked [WP-0071](/home/grunclepug/code/.worktrees/oxel/t3-fcbccb82-658db1ba77785ec3/docs/plan/wp/WP-0071-distant-terrain-shimmer.md) blocked and recorded the evidence. The correction and filtering trials still fail; the proposed reconstruction changes an explicit SPEC 7.11 requirement.

Recommend a bounded prototype. Acceptance criteria remain unchanged. `git diff --check` passes; full workspace validation and quiet timings remain pending.

DECISION: needs-user Approve a SPEC 7.11 prototype resolving terrain shading attributes from the triangle containing the primary texel centre instead of extrapolating from the pixel's triangle, with no colour history and all acceptance criteria unchanged?

### After round 3 (gpt-sol-xhigh, 2026-11-13)

The WP supports the builder's stop. The owner decision explicitly says:
"if it doesn't, report the measurements and stop rather than widening the
change." The preserved full prototype walk fails the street guard at
3.115% crawl / 1.136% shimmer (0 passed, 1 failed, 271.87 s). Combined
valley and ridge meet their overall limits, both exact near-band guards
pass, and between-anchor crawl is zero. This is not acceptance passing.

Inspected `git diff master --stat`, the renderer/test changes, SPEC 7.6,
7.8, 7.11 and 8.6, the round-3 session result, and the preserved source
and measurement/validation logs. The trial does not exhaust the approved
containing-triangle design. In
`target/terrain-centre-prototype/terrain.wgsl:274`, `terrain_centre` clamps
the cell to the current patch, returns its last extrapolation after at
most eight iterations, and does not prove a containing-triangle hit.
The shared composite reconstructs only the offset's two tangent-axis
components (`composite.wgsl:418`); equality with a centre on another
triangle was not tested. Exact texel/projection/mip/source-triangle
identity and stable carried attributes were not tested either. These
are concrete implementation or verification limitations, not measured
attributions of the remaining street shimmer or proof of a passing fix.

Recommend authorizing one further bounded round within the same spatial
design, without colour history or unrelated filtering changes. First
retain an executable regression on the pinned street path recording exact
world texel, projection/sign, mip and morphed source-triangle identities
across re-anchors, plus resolved position, normal, weights and macro
variation. Resolve patch crossings and detect unsuccessful side lookups
rather than silently accepting extrapolation. Verify the composite's
reconstructed centre against the shaded centre before interpreting a
full-look street measurement. Any attachment-contract change beyond the
approved design must be identified for approval, not silently introduced.
Only after these prerequisites should the full acceptance walk be repeated.
Do not repeat the unchanged mip grids or broaden to colour history.

The owner stop condition prevents automatically starting that round; this
evaluation does not override it. No Goal, criterion, scope, SPEC, renderer
or golden is changed. Quiet baseline/after timings and island budgets,
complete workspace validation and WPO verification remain pending. The
loaded 2.21 ms RTX result warrants checking lookup cost but proves no
comparable 1 ms delta. Saved logs support restored-renderer format/lint
and focused attachment checks; no new rendering inputs changed here, so
expensive rendering runs were not repeated. `git diff --check` passes.

DECISION: needs-user Approve one further bounded SPEC 7.11 prototype round to resolve cross-patch lookup and verify exact texel identity and composite-centre reconstruction, with no colour history and all acceptance criteria unchanged?
### After round 3 (gpt-sol-xhigh, 2026-11-13 22:45)
Marked [WP-0071](/home/grunclepug/code/.worktrees/oxel/t3-fcbccb82-658db1ba77785ec3/docs/plan/wp/WP-0071-distant-terrain-shimmer.md:195) blocked and recorded the evaluation. Street still fails at 3.115% crawl / 1.136% shimmer. Lookup and reconstruction checks remain incomplete, so the design is not exhausted; the owner’s explicit stop instruction requires renewed approval. `git diff --check` passes.

DECISION: needs-user Approve one further bounded SPEC 7.11 prototype round to resolve cross-patch lookup and verify exact texel identity and composite-centre reconstruction, with no colour history and all acceptance criteria unchanged?

### After round 5 (gpt-sol-xhigh, 2026-11-14)

The WP supports the builder's attachment-contract block. The split already
authorizes completing the containing-triangle reconstruction and requires
resolving the 1.35 m composite-centre discrepancy; the historical street
stop conditions no longer block this WP. However, the project rule says
"Changing what the spec says needs my approval" (project instructions).
SPEC 7.1 specifies an Rgba16Float `canvas_normal` carrying the octahedral
normal and surface-axis offset; 7.6 step 6 puts that offset in this target.
The proposed additional signed coordinate in a different HDR attachment,
with a terrain mask bit, extends that shared contract. The approved 7.11
rewrite does not expressly approve this extension. Do not treat this
evaluation as approval to change it.

Inspected `git diff master --stat`, the relevant renderer/test/report diffs,
SPEC 7.1, 7.6, 7.8, 7.11 and 8.8, the round-5 session result, diagnostic
source and saved logs. The actual consumer rebuilds the offset as
`T * offset.x + B * offset.y`, with both axes perpendicular to the encoded
normal. A containing-triangle centre need not lie in that plane. The
correlated diagnostic (`target/terrain-round5-diagnosis-final.txt`) passes
in 120.48 s and reproduces 295104 crawling / 107608 shimmering pixels.
Maximum discarded normal displacement is 1.3546716 m; estimated tangent
rounding is at most 0.0019107027 m. Normal loss exceeds 1 mm on 88058
shimmering pixels. The analytic test passes for coplanar and both signed
nonplanar offsets. These results isolate the large error in the existing
encoding, independently of lookup repair; they do not prove that a revised
encoding will meet stability or performance targets.

Recommend approving a bounded extension carrying terrain's signed normal
offset in an unused HDR alpha channel, tagged by a terrain mask bit, while
preserving the geometric normal, raster-point distance, other surfaces and
the absence of colour history. Document the validated layout in SPEC 7.1
and 7.6 as well as the already approved 7.11 change. If approved, first
validate shaded/composite-centre agreement through the actual attachments
(including quantization and unsnapped, cross-patch and side-lookup cases),
then complete containment and explicit fallback handling. Re-run the
original combined valley/ridge paths after these changes; do not reuse
round 3's passing ratios as acceptance for a different composite.

Acceptance remains incomplete: the production contract fix still gives
ridge near shimmer 15748 / 10691078 against the pinned 15457 / 10691078.
The old prototype's valley/ridge near counts 90291 / 71938626 and
15254 / 10691078 pass those guards but precede the required gate fixes.
Keep the independently runnable street report and its unchanged WP-0089
targets. Saved logs support production format/lint, diagnostic Clippy,
the analytic test and the street report passing; they do not establish
complete workspace tests, quiet comparable timings or WPO verification.
No verify log is present in the WP run directory. Quiet timing remains
coordinator-scheduled after functional work, not a reason to stop earlier.

All four diagnostic source baselines match their checked SHA-256 values.
No render inputs changed in this evaluation, so no expensive rendering or
workspace tests were repeated and no evidence was regenerated. Only this
WP file was edited; Goal, criteria, Progress log and Review are unchanged
by the edit. `git diff --check` passes. The decision is logged through WPO.

DECISION: needs-user Approve a bounded SPEC 7.1/7.6 attachment-contract extension carrying terrain's signed normal offset in an unused HDR alpha channel with a terrain mask bit, with no colour history and all WP-0071 acceptance gates unchanged?
### After round 5 (gpt-sol-xhigh, 2026-11-14 11:31)
Marked [WP-0071](/home/grunclepug/code/.worktrees/oxel/t3-fcbccb82-658db1ba77785ec3/docs/plan/wp/WP-0071-distant-terrain-shimmer.md:279) blocked and logged the evaluation.

Diagnostics confirm 1.35467 m of discarded normal displacement. The proposed correction extends SPEC 7.1/7.6 beyond the approved 7.11 change; the project rule requires approval. Acceptance remains incomplete. `git diff --check` passes.

DECISION: needs-user Approve a bounded SPEC 7.1/7.6 attachment-contract extension carrying terrain's signed normal offset in an unused HDR alpha channel with a terrain mask bit, with no colour history and all WP-0071 acceptance gates unchanged?

### After round 6 (gpt-sol-xhigh, 2026-11-14)

Continue with performance measurement after the coordinator reconfirms an
exclusive window. The WP supports the builder's stop: its quiet-window
instruction explicitly says to stop timing when contention returns, and
`target/terrain-quiet/preflight-initial.txt` records 99.78% fresh CPU busy
on 32 CPUs, load 6.1235 / 4.8320 / 9.6133. The preflight computes busy time
from two aggregate CPU-counter samples correctly. The earlier coordinator
sample is dated 12:39:45; the rejected sample is dated 12:50:39. The saved
recovery verification also ran builds and renders between them, completing
at 12:49:40. These records do not identify the source of the later load;
they do show that the earlier passing sample cannot validate the later
timing window. No timing was started by the resumed builder.

Checked `git diff master --stat`, the terrain/renderer/composite/test diffs,
the approved SPEC 7.1/7.6/7.11 contracts and 8.6 targets, and saved validation
logs. `target/terrain-round6-complete-validation.txt` reaches the end of
workspace targets, documentation tests and the locked release build without
a failure. `attempt-6-recovery-verify-123953.log` records exit 0 for all five
recovery checks, including lint, renderer tests and the full terrain walk.
The latter reproduces valley 0.906/0.133% and ridge 0.897/0.181%
crawl/shimmer, near shimmer 89605/71938626 and 15049/10691078, and zero
between-anchor crawl. Both pinned near-band guards pass. The unchanged
street report still misses its WP-0089 targets; it is not this WP's gate.
The loaded frame times in these logs do not satisfy criterion 4.

A read-only one-second sample during this evaluation gives 0.6234% fresh
CPU busy, load 1.1143 / 3.0776 / 8.2046 on 32 CPUs. This supports treating
the latest block as transient machine contention, not exhausted capability
or a new design decision. It is not a reserved-window confirmation or
performance acceptance evidence.

The next round should focus only on completing the remaining measurements.
Have the coordinator confirm exclusivity with WP-0061 and ensure recovery
checks, builds and other renders have settled. Prepare and preserve both
unchanged-baseline and final release executables before the timed interval;
if preparation is still needed, arrange it outside that interval. Measure
them serially with the same terrain-walk timing harness, shots, settings,
adapters and view distances, each with a fresh preflight and reported load.
Record the comparable delta against the unchanged at-most-1-ms guard and
coordinate the island budget measurements with WP-0061. A rejected
preflight returns timing to the coordinator for rescheduling; it calls for
neither a new rendering design nor another capability escalation. Do not
repeat unchanged diagnostic sweeps or functional runs before the timing.
After measurements, run the required WPO verification outside the exclusive
timing interval; a saved functional pass does not waive that gate.

All acceptance criteria remain unchanged, and acceptance is incomplete
until the quiet timings and WPO gate are established. No renderer inputs
changed in this evaluation, so no builds, renders or expensive tests were
repeated. Only this evaluation entry was edited; `git diff --check` passes.

DECISION: continue
### After round 6 (gpt-sol-xhigh, 2026-11-14 12:55)
Recorded the evaluation in [WP-0071](/home/grunclepug/code/.worktrees/oxel/t3-fcbccb82-658db1ba77785ec3/docs/plan/wp/WP-0071-distant-terrain-shimmer.md:370).

The builder correctly stopped on host contention. Saved functional checks pass; quiet timings and WPO verification remain pending. Resume measurement after the coordinator reconfirms exclusivity. Acceptance criteria are unchanged. `git diff --check` passes.

DECISION: continue
### After round 7 (gpt-sol-xhigh, 2026-11-14 13:25)
Revised [WP-0071](/home/grunclepug/code/.worktrees/oxel/t3-fcbccb82-658db1ba77785ec3/docs/plan/wp/WP-0071-distant-terrain-shimmer.md:84) to follow the newer coordinator decision: preserve lookup evidence for WP-0091, extract the contract fix, then revalidate and measure quiet timings.

Acceptance criteria, Progress log and Review were untouched. `git diff --check` passed; expensive tests were not repeated.

DECISION: revise

### After round 9 (gpt-sol-xhigh, 2026-11-14)

Continue after the coordinator reserves the next quiet window. The WP
supports the builder's stop: the latest delivered coordinator instruction
explicitly requires preparing both executables, completing functional
validation, logging readiness and stopping until the reservation is recorded.
Round 9 completed that preparation. This is a scheduling dependency, not
an exhausted implementation or a decision requiring further user approval.

Checked `git diff master --stat`, the retained renderer/test/report diffs,
SPEC 7.1/7.6/7.8/7.11/8.6, the builder session artifacts in
`.orchestration/runs/WP-0071`, and the durable contract-validation logs.
The production shader change matches the existing world/composite oct-normal
and half-rounded tangent-offset contract. The lookup and attachment
extensions are removed; SPEC, composite and terrain infrastructure match
df276b46ab. Fresh complete workspace targets and documentation tests pass,
followed by the locked release build (41.03 s). The original combined walk
passes: valley 0.927/0.148%, near 100246/71938626; ridge 0.899/0.183%,
near 15748/10691078; zero between-anchor crawl. These meet the current,
coordinator-approved criteria. The unchanged street report still misses
its WP-0089 targets and remains outside this WP's acceptance gate.

Both prepared release timing executables exist and match their saved
SHA-256 values. The timing functions are byte-identical and match the
recorded harness hash. The six historical diagnostic baselines and exact
replacements check passes; `git diff --check` passes. No builds, renders
or unchanged expensive tests were repeated during this evaluation.

The next builder should measure only after renewed exclusivity with
WP-0061 and the other engine/game lanes is recorded. Alternate the pinned
baseline and contract-only executables twice, with identical shots,
settings and view distances on both adapters, a fresh passing preflight
before every run, and reported load and deltas against the unchanged
at-most-1-ms limit. Preserve these new results separately from the rejected
lookup timings. A rejected preflight returns scheduling to the coordinator;
do not loop on load or repeat implementation work while awaiting a window.
Coordinate the island checks with WP-0061, then run required WPO verification
outside the timed interval. Quiet performance acceptance and WPO verify
remain pending; historical lookup failures neither establish a contract-only
regression nor waive this gate. Goal, criteria, Steps, Progress log and
Review remain unchanged.

DECISION: continue
### After round 9 (gpt-sol-xhigh, 2026-11-14 14:18)
Recorded the evaluation in [WP-0071](/home/grunclepug/code/.worktrees/oxel/t3-fcbccb82-658db1ba77785ec3/docs/plan/wp/WP-0071-distant-terrain-shimmer.md:525).

Saved functional checks pass; timing executables and hashes verify. Resume after the coordinator reserves a quiet window. The ≤1 ms timing gate and WPO verification remain pending. Acceptance criteria are unchanged; `git diff --check` passes.

DECISION: continue

### After round 10 (gpt-sol-xhigh, 2026-11-14)

Revise the remaining Steps to separate the coordinator prerequisite from
timing and final verification. The WP supports the builder's stop: the
latest delivered coordinator instruction explicitly requires readiness and
then stopping until a renewed reservation is recorded. No such reservation
appears in the current Context or delivered inbox. Repeating an unconditional
continue has produced another scheduling-only round; more implementation
effort cannot supply the coordinator's exclusivity confirmation. The new
Context note makes that dependency explicit before the next dispatch.

Checked `git diff master --stat`, the retained renderer/test/report diffs,
SPEC 7.1/7.6/7.8/7.11/8.6, and the saved builder/verification logs in
`.orchestration/runs/WP-0071`. The terrain output matches the existing
world/composite oct-normal and half-rounded tangent-offset contract; SPEC,
composite, world shader and terrain infrastructure match df276b46ab.
Durable extraction evidence reaches the end of workspace targets,
documentation tests and locked release build (41.03 s), with no failed
test suite. The full walk meets the current valley/ridge overall and exact
near-band guards, with zero between-anchor crawl; the street remains an
independent WP-0089 target miss. These results require no repeated renders.

Both prepared executables still match their saved and durable SHA-256
values. The `times` and `timing_report` functions match exactly between
baseline and contract-only sources, and the current recorded harness hash
matches. A first check using `sha256sum -c` rejected the raw digest files;
direct digest comparison passes. An initial whole-tail source comparison
included the baseline's appended test/comment; comparing the actual two
functions passes. The six production/historical-restoration checks pass.

Only this WP file is revised. Goal, acceptance criteria, Progress log and
Review have unchanged section hashes; `git diff --check` passes.
No build, render, functional suite or WPO verification
was run during this evaluation. Quiet performance acceptance and WPO verify
remain required after the coordinator records the window.

DECISION: revise
### After round 10 (gpt-sol-xhigh, 2026-11-14 14:25)
Revised [WP-0071](/home/grunclepug/code/.worktrees/oxel/t3-fcbccb82-658db1ba77785ec3/docs/plan/wp/WP-0071-distant-terrain-shimmer.md:115) to require a recorded coordinator reservation before another builder round.

Saved functional evidence and executable hashes check out. Acceptance criteria remain unchanged; quiet timings and WPO verification are pending. `git diff --check` passes.

DECISION: revise

### After round 11 (gpt-sol-xhigh, 2026-11-14)

Continue only after the coordinator satisfies the existing reservation
prerequisite. The WP supports the builder's stop: the latest delivered
instruction, `inbox/delivered/1794688758255938152.md`, requires readiness
and then stopping until a new exclusive window is recorded. The current
Context, delivered inbox and round-10/11 session results contain no renewed
reservation. The previous evaluation already made the Steps unambiguous;
another revision or scheduling-only builder round cannot supply exclusivity.

Checked `git diff master --stat`, the retained shader/regression/harness
diffs, relevant SPEC contracts and the saved session/verification logs.
The contract-only extraction remains intact: SPEC, composite, world shader
and terrain infrastructure match df276b46ab. Durable functional logs reach
the end of workspace targets, documentation tests and the locked release
build (41.03 s), with no failed suite. The combined valley/ridge report
meets the current overall and exact near-band criteria, with zero crawl
between re-anchors. The street remains a separate WP-0089 target miss.

Both prepared executable hashes match their local and durable records.
The baseline and current `times` and `timing_report` functions match; the
saved harness digest also matches its original recording method (the
source suffix after `fn times(`). The six historical source/restoration
checks and `git diff --check` pass. No build, render, functional suite or
timing was repeated. The only saved WPO verification log is the historical
round-6 recovery check; it does not verify the extracted deliverable.

The next action belongs to the coordinator: hold WP-0061 and the other
engine/game builds and renders, settle stale continuations, and record the
renewed reservation and fresh preflight before dispatch. Then the builder
checks the prepared hashes, alternates baseline/contract-only twice on
both original adapters with fresh per-run preflights, preserves the new
evidence separately, and runs WPO verification after the timing interval.
If contention returns, return scheduling to the coordinator without a
load-wait loop or another unchanged functional run. Quiet performance
acceptance and WPO verification remain pending; every criterion stays.
No capability escalation or further user design decision is indicated.
This coordinator action was recorded through WPO log.

DECISION: continue
### After round 11 (gpt-sol-xhigh, 2026-11-14 14:31)
Recorded the evaluation in [WP-0071](/home/grunclepug/code/.worktrees/oxel/t3-fcbccb82-658db1ba77785ec3/docs/plan/wp/WP-0071-distant-terrain-shimmer.md:667).

The builder correctly stopped. The coordinator must record an exclusive quiet window before another dispatch. Saved functional evidence and executable hashes check out; quiet timing and WPO verification remain pending. Acceptance criteria are unchanged. `git diff --check` passes.

DECISION: continue
### After round 13 (gpt-sol-xhigh, 2026-11-14 14:57)
Revised [WP-0071](/home/grunclepug/code/.worktrees/oxel/t3-fcbccb82-658db1ba77785ec3/docs/plan/wp/WP-0071-distant-terrain-shimmer.md:147) to address the measured lavapipe regression and overlapping continuations. Next steps require one execution owner, cost attribution, then fresh quiet timing.

Acceptance criteria remain unchanged. Executable hashes, historical restoration checks and `git diff --check` pass. Quiet performance acceptance and WPO verification remain pending.

DECISION: revise

### After round 14 (gpt-sol-xhigh, 2026-11-14)

Continue only after the coordinator satisfies the existing execution-owner
prerequisite. The WP supports the builder's stop: Steps explicitly require
settling the overlapping round-13 continuations and their child commands,
recording the end of window 2 and assigning one execution owner before
another dispatch. Neither the current Context nor the delivered inbox
records that settlement; the latest delivered message remains
`1794688758255938152.md`. Round 14 correctly started no diagnostics.
The previous revision already makes this order unambiguous. Another
revision, capability escalation or user design decision cannot supply the
missing coordinator action. This decision does not waive that prerequisite
or authorize an immediate builder redispatch.

The coordinator's next action is to settle both predecessor continuations
and their exact child commands, prevent old completion notices from
restarting them, and record the window transition and the sole execution
owner. Then dispatch that owner for the already-scoped contract-only cost
attribution outside acceptance timing. A new quiet reservation is needed
after attribution and any resulting preparation, not before the diagnostic
work. Do not send another builder merely to request the same settlement.

Checked `git diff master --stat`, the retained shader/regression/harness
diffs, the relevant SPEC contracts, round-13/14 session logs and durable
validation evidence. Both prepared executable hashes match their local,
durable and round-13 records. SPEC, world/composite shaders and terrain
infrastructure match df276b46ab. The saved full workspace log has no failed
suite and reaches the locked release build (41.03 s); the combined walk
meets the current valley/ridge limits and exact near-band guards, with
zero between-anchor crawl. The unchanged street remains WP-0089's report.
Only the historical round-6 recovery verification log is present; it does
not verify the extracted deliverable.

The first quiet pair remains a real criterion-4 failure: lavapipe
32.25 to 34.00 ms (+1.75 ms), RTX 1.36 to 1.39 ms (+0.03 ms), with passing
preflights. The conflicting second pair stays excluded. World/composite
stage-mean increases of 0.618/0.384 ms are attribution leads, not an
additive explanation of the total median. The next owner should separate
producer encoding from corrected-data consumer work with per-shot/pass
evidence, especially SSAO's data-dependent sample acceptance and branches.
Restore all diagnostic knockouts and retain only correctness-equivalent
optimizations within the existing half-rounded attachment contract. The
lookup investigation remains WP-0091's work. If production changes, repeat
the required functional gates and prepare new executable/harness records;
otherwise reuse the verified evidence. A complete new two-pair sequence on
both original adapters still needs coordinator exclusivity and fresh
per-run preflights, followed by WPO verification outside the interval.

Only this evaluation entry was added. Goal, criteria, Steps, Progress log
and Review are unchanged. No build, render, diagnostic sweep or expensive
test was repeated. Performance acceptance and WPO verification remain
pending.

DECISION: continue
### After round 14 (gpt-sol-xhigh, 2026-11-14 15:03)
Recorded the evaluation in [WP-0071](/home/grunclepug/code/.worktrees/oxel/t3-fcbccb82-658db1ba77785ec3/docs/plan/wp/WP-0071-distant-terrain-shimmer.md:796).

The builder correctly stopped. The coordinator must settle overlapping continuations and assign one execution owner before cost attribution proceeds. The +1.75 ms lavapipe regression and WPO verification remain unresolved.

Acceptance criteria are unchanged. Only the WP file changed; `git diff --check` passes.

DECISION: continue

### After round 15 (gpt-sol-xhigh, 2026-11-14)

Continue only after the coordinator completes the existing execution-owner
prerequisite. The WP supports the builder's stop: Steps require settlement
of the overlapping round-13 continuations and their child commands, the end
of window 2, and one assigned owner before another builder dispatch. The
current Context and delivered inbox still contain no such record; the latest
delivered instruction remains `1794688758255938152.md`. Rounds 14 and 15
therefore did not attempt the cost-attribution spike. Their repeated stops
show an unmet coordinator dependency, not failure of that implementation
step or exhausted code-hard capability. The WP already states the ordering
unambiguously; another scope revision or user design decision is unnecessary.

The coordinator must settle both predecessor continuations and their exact
child commands, prevent stale completions from restarting them, and record
the window transition and sole execution owner before redispatch. This
continue decision does not supply that confirmation. Once recorded, dispatch
the owner for contract-only cost attribution outside acceptance timing:
separate producer encoding from corrected-data consumer work, especially
SSAO, using per-shot/pass evidence. Restore diagnostic knockouts and retain
only measured, correctness-equivalent optimizations under the existing
half-rounded attachment contract. WP-0091 retains the lookup investigation.

Checked `git diff master --stat` and the relevant diffs against pinned
`df276b46ab`, round-13/14/15 session logs and durable validation evidence.
The production change remains the contract correction and its regression;
SPEC, world/composite shaders and terrain infrastructure match the pinned
baseline. Both prepared executable hashes match the round-13 evidence, and
all six historical source/restoration checks pass. The saved workspace log
contains 72 passing test-result summaries with zero failed tests and reaches
the locked release build (41.03 s). The combined walk meets current
valley/ridge limits and exact near-band guards, with zero between-anchor
crawl; the street remains the independent WP-0089 report.

The first valid quiet pair still fails criterion 4: lavapipe increases by
1.75 ms against the unchanged 1 ms limit; the conflicting second pair stays
excluded. Neither repeated scheduling nor the old lookup cost breakdown
resolves that contract-only failure. After attribution, revalidate and
prepare new binaries if production changes; otherwise reuse unchanged
functional evidence. Then obtain a new coordinator-reserved exclusive
window for the complete two-pair sequence on both original adapters, with
fresh per-run preflights, followed by WPO verification outside the interval.
Only the historical round-6 recovery verification log exists; extraction
verification and quiet performance acceptance remain pending.

Only this evaluation entry was added. Goal, criteria, Steps, Progress log
and Review are unchanged. No build, render or expensive test was repeated;
`git diff --check` passes. The coordinator action is recorded through WPO log.

DECISION: continue
### After round 15 (gpt-sol-xhigh, 2026-11-14 15:09)
Recorded the evaluation in [WP-0071](/home/grunclepug/code/.worktrees/oxel/t3-fcbccb82-658db1ba77785ec3/docs/plan/wp/WP-0071-distant-terrain-shimmer.md:867).

The builder correctly stopped. The coordinator must settle overlapping continuations and assign one owner before cost attribution proceeds. The +1.75 ms lavapipe failure and WPO verification remain unresolved.

Acceptance criteria are unchanged; `git diff --check` passes.

DECISION: continue
### After round 17 (gpt-sol-xhigh, 2026-11-14 15:25)
Revised [WP-0071](/home/grunclepug/code/.worktrees/oxel/t3-fcbccb82-658db1ba77785ec3/docs/plan/wp/WP-0071-distant-terrain-shimmer.md:193). The builder correctly stopped after completing its assigned timings. The coordinator must release the window before cost attribution resumes; the earlier performance failure remains unresolved.

Acceptance criteria, Progress log and Review are unchanged. Hash checks and `git diff --check` pass. WPO verification remains pending.

DECISION: revise

### After round 18 (gpt-sol-xhigh, 2026-11-14)

Continue only after the coordinator completes the existing window-release
and execution-owner prerequisite. The WP supports the builder's stop: the
15:13 settlement says to "log the three valid pairs' deltas and stop", and
the after-round-17 Context and Steps require a recorded end of window 2,
settlement of predecessor timing children and one owner for work outside
acceptance timing. Neither current Context nor the delivered inbox records
that transition; the latest delivered message is still
`1794688758255938152.md`. Round 18 therefore correctly started no diagnostics.
The remaining Steps already state the required order. Another scope
revision or more capable builder cannot supply coordinator authorization;
do not dispatch another prerequisite-only round. This decision does not
release the window or authorize immediate builder execution.

After recording the transition, dispatch the sole owner for the already
scoped contract-only cost attribution. Use all three valid pairs and add
per-shot/pass samples only where the saved evidence is insufficient to
separate encoding work, corrected-data consumer work (especially SSAO) and
run variation. Restore diagnostic knockouts; retain only measured,
correctness-equivalent changes under the existing half-rounded attachment
contract. Revalidate changed production inputs before arranging any fresh
exclusive acceptance timing. Do not repeat unchanged timings to select
favourable pairs or restart WP-0091's lookup investigation.

Checked `git diff master --stat`, relevant diffs against `df276b46ab`, SPEC
7.1/7.6/7.8/7.11/8.6, round-17/18 session logs and durable evidence. The
production change remains the terrain contract correction and rendered
regression; SPEC, world/composite shaders and terrain infrastructure match
the pinned baseline. Both prepared executable hashes, identical timing
functions, recorded harness digest and all six historical restoration
checks pass. The saved workspace log has 72 passing summaries, zero failed
tests and the completed locked release build (41.03 s). Saved valley/ridge
counts meet the current overall and exact near-band guards, with zero
between-anchor crawl; the street remains WP-0089's independent report.

All three valid timing pairs remain evidence: lavapipe deltas +1.75,
+0.35 and +0.68 ms; RTX +0.03, +0.04 and +0.04 ms. The first valid
lavapipe failure against criterion 4 remains unresolved; the conflicting
round-13 second pair stays excluded. Passing later pairs do not waive the
failure. WPO verification remains pending outside the timing interval;
only the historical round-6 recovery verification log is present. No new
spec decision, split or capability escalation is indicated. No build,
render or expensive test was repeated; only this evaluation entry changed.

DECISION: continue
### After round 18 (gpt-sol-xhigh, 2026-11-14 15:31)
Recorded the [evaluation](/home/grunclepug/code/.worktrees/oxel/t3-fcbccb82-658db1ba77785ec3/docs/plan/wp/WP-0071-distant-terrain-shimmer.md:1005). The builder correctly stopped. Before redispatch, the coordinator must release window 2, settle prior timing children and assign one owner for cost attribution.

The +1.75 ms lavapipe failure and WPO verification remain unresolved. Hash checks and `git diff --check` pass. Acceptance criteria and all other files are unchanged.

DECISION: continue

### After round 19 (gpt-sol-xhigh, 2026-11-14)

Continue only after the coordinator completes the existing prerequisite.
The WP supports the builder: the 15:13 settlement orders the timing owner
to log and stop, and Context/Steps require a recorded window-2 release,
settlement of predecessor timing children and one cost-attribution owner.
Neither the current Context nor the pending/delivered inbox records that
transition; `1794688758255938152.md` is still the latest delivered message.
Rounds 18 and 19 did not attempt, or fail, the scoped attribution spike.
Another builder dispatch cannot supply coordinator authorization. Do not
redispatch until the coordinator records those three prerequisites; this
decision neither releases the window nor authorizes immediate execution.

After release, start with the existing contract-only attribution step.
The saved harness pools twenty frames from each of nine shots and retains
only aggregate stage means, so it cannot locate the first pair's excess.
Collect the missing per-shot/pass samples outside acceptance timing and
separate producer encoding from corrected-data consumer work, including
SSAO's data-dependent branches. Preserve all valid pairs and restore all
diagnostic knockouts. Retain only measured, correctness-equivalent changes
within the half-rounded attachment contract; revalidate changed inputs
before any new exclusive acceptance window. Do not repeat unchanged
timings to select favourable pairs or restart WP-0091's lookup work.

Checked `git diff master --stat`, the relevant diffs against `df276b46ab`,
SPEC 7.1/7.6/7.8/7.11/8.6, round-18/19 session logs and durable evidence.
The renderer still contains only the attachment correction and regression;
SPEC, world/composite shaders and terrain infrastructure match the pinned
baseline. Both prepared executable hashes and the actual timing functions
match their records. An initial harness check included the marker itself;
using the recorded suffix after `fn times(` matches the saved digest.
All six historical production/restoration checks pass. The saved workspace
log has 72 passing summaries, no failed tests and the completed locked
release build (41.03 s); valley/ridge counts meet the current overall and
exact near-band guards. The street remains WP-0089's independent report.

All three valid pairs remain evidence, including the first +1.75 ms
lavapipe failure against criterion 4; later passing pairs do not waive it.
The conflicting round-13 second pair remains excluded. Only the historical
round-6 recovery verify log exists; extracted-deliverable WPO verification
is still required outside the timing interval. The remaining block is
coordinator action, not a scope ambiguity, capability limit or user design
decision. Existing Steps already state the correct order. Only this
evaluation entry was added; no build, render or expensive test was repeated.

DECISION: continue
### After round 19 (gpt-sol-xhigh, 2026-11-14 15:37)
Recorded the [evaluation](docs/plan/wp/WP-0071-distant-terrain-shimmer.md:1065). The builder correctly stopped. Coordinator release and sole ownership must be recorded before redispatch for cost attribution.

The +1.75 ms lavapipe failure and WPO verification remain unresolved. Acceptance criteria are unchanged. Only the WP file changed; `git diff --check` passes.

DECISION: continue
### After round 22 (gpt-sol-xhigh, 2026-11-15 06:08)
Revised [WP-0071](/home/grunclepug/code/.worktrees/oxel/t3-fcbccb82-658db1ba77785ec3/docs/plan/wp/WP-0071-distant-terrain-shimmer.md:247) to put cost attribution before further acceptance timing.

R1-F1 remains blocking; R1-F2’s archive fix checks out. All acceptance criteria remain unchanged. `git diff --check` passes, and no other files changed.

DECISION: revise

### After round 23 (gpt-sol-xhigh, 2026-11-15)

Continue only after the coordinator completes the existing prerequisite.
The WP supports the builder's stop: window 3 orders logging the verdict
and stopping, and the after-round-22 Context and Steps require its recorded
closure, confirmation that predecessor commands have settled, one assigned
execution owner and an explicitly authorized diagnostic timing interval.
Neither current Context nor the delivered inbox records that transition;
`1794688758255938152.md` remains the latest delivered message. Round 23
did not attempt the attribution spike. The existing Steps are unambiguous;
another builder dispatch cannot supply coordinator authorization. Do not
dispatch another prerequisite-only round. This decision does not close
the window or authorize diagnostic measurements.

R1-F1 remains BLOCKING. The reviewer is supported by criterion 4 and the
accepted 16:20 disposition: confirmation deltas are +1.13/+1.14/+0.48 ms
on lavapipe and +0.04/+0.03/+0.05 ms on RTX, with all six passing
preflights. Two software pairs fail. The earlier +1.75 ms failure stays
valid; the conflicting round-13 second pair stays excluded. R1-F2's fix
addresses its reproduced defect: the historical diagnostic applies to a
pinned export, and the live swapper and Makefile/README/Try it entry points
are absent. Retain its existing fixed answer for the reviewer to rule on;
no further diagnostic rewrite is needed.

After the coordinator records the transition, the next builder should
perform the already-scoped contract-only attribution spike: preserve shot,
frame and pass identities, compare old/corrected producers with the full
look and then with SSAO disabled on both, and restore every knockout.
Prepare builds before the authorized diagnostic interval. Use the samples
to locate the pooled median's movement before choosing a measured,
correctness-equivalent optimization under the half-rounded contract.
The stable composite cost is a lead, not proof of an SSAO cause. Revalidate
any retained production change before a new exclusive three-pair acceptance
sequence under the unchanged every-pair-at-most-1-ms rule. Do not repeat
unchanged confirmations or restart WP-0091's lookup work. No capability
limit, scope ambiguity or new user design decision is demonstrated.

Checked `git diff master --stat`, the relevant pinned-baseline diffs,
SPEC contracts, findings ledger and rounds 21-23 session logs. All six raw
confirmation records match the durable report; both executable hashes and
the harness digest still match. Both archive patches apply in memory to
`df276b46ab`; the diagnosis reproduces all six historical source hashes.
SPEC, world/composite shaders and terrain infrastructure match the pinned
baseline. Round-20 verification passed; round 21 stopped before checks on
unanswered R1-F1. Those records do not waive failed performance acceptance
or final verification after production changes. Two initial evaluator
check scripts failed on patch-format and JSON-field assumptions; corrected
read-only checks pass. No build, render, timing or WPO verification was
repeated. Only this evaluation entry was added; every other WP section and
all 32 other dirty/untracked files are unchanged. `git diff --check` passes.

DECISION: continue
### After round 23 (gpt-sol-xhigh, 2026-11-15 06:16)
Recorded the [evaluation](/home/grunclepug/code/.worktrees/oxel/t3-fcbccb82-658db1ba77785ec3/docs/plan/wp/WP-0071-distant-terrain-shimmer.md:1237).

The builder correctly stopped. Before redispatch, the coordinator must close window 3, confirm prior commands settled, assign one owner and authorize diagnostic timing.

R1-F1 remains blocking; R1-F2’s fix checks out. Only the evaluation section changed; `git diff --check` passes.

DECISION: continue

### After round 24 (gpt-sol-xhigh, 2026-11-15)

Continue only after the coordinator satisfies the existing dispatch
prerequisite. The WP supports the builder's stop: window 3 orders logging
the verdict and stopping, and Steps require recorded closure, settlement
of predecessor commands, one attribution owner and explicit diagnostic
timing authorization. Current Context and the delivered inbox still lack
that transition; the latest delivered message is `1794688758255938152.md`.
Rounds 23 and 24 therefore never attempted the attribution spike. Do not
dispatch round 25 merely to check the same prerequisite. This decision
does not close the window, settle other sessions or authorize measurements.
The coordinator must record those actions before dispatch. The existing
WP already states this order; another revision, capability escalation,
split or user design decision cannot supply the missing coordination.

R1-F1 remains BLOCKING under criterion 4 and the accepted confirmation
rule: lavapipe deltas +1.13/+1.14/+0.48 ms include two failures; RTX
+0.04/+0.03/+0.05 ms passes. All six raw timing/preflight records agree
with the compact report. Keep the earlier valid +1.75 ms failure and
exclude the conflicting round-13 second pair. R1-F2's archive fix addresses
its reproduced defect: the pinned-export patch is present, the live source
swapper is absent and Makefile/README/Try it no longer invoke it. Retain
the existing fixed answer for the reviewer; no further rewrite is needed.

After the coordinator records the transition, prepare diagnostic builds
before the authorized interval, then perform the existing shot/frame/pass
attribution step. Compare old/corrected producers with the full look and
with SSAO disabled on both sides; restore every knockout. The current
harness discards sample identities, so aggregate stage means cannot locate
the pooled median's movement or prove SSAO causes the cost. Retain only a
measured, correctness-equivalent optimization under the half-rounded
attachment contract. Revalidate changed production inputs before fresh
three-pair acceptance timing under the unchanged every-pair-at-most-1-ms
rule. Do not repeat unchanged confirmations or restart WP-0091's lookup.

Checked `git diff master --stat`, relevant production/test diffs, SPEC
contracts, findings and rounds 22-24 session logs. SPEC, world/composite
shaders and terrain infrastructure match `df276b46ab`; both prepared
executable hashes, the recorded harness digest and identical timing
functions check. Both archive patches parse. Saved verification logs show
passing functional checks, which do not waive failed performance acceptance.
Only this evaluation entry changed: all other WP sections and all 32 other
dirty/untracked files are unchanged, and `git diff --check` passes. No
build, render, timing or WPO verification was repeated.

DECISION: continue
### After round 24 (gpt-sol-xhigh, 2026-11-15 06:22)
Recorded the [evaluation](/home/grunclepug/code/.worktrees/oxel/t3-fcbccb82-658db1ba77785ec3/docs/plan/wp/WP-0071-distant-terrain-shimmer.md:1305).

Before another builder dispatch, the coordinator must close window 3, confirm prior commands settled, assign one owner and authorize diagnostic timing. Then proceed with cost attribution.

R1-F1 remains blocking; R1-F2’s fix is supported. Acceptance criteria are unchanged. `git diff --check` passes; all other files are unchanged. No builds or timings ran.

DECISION: continue
### After round 26 (gpt-sol-xhigh, 2026-11-15 06:48)
Revised [WP-0071](/home/grunclepug/code/.worktrees/oxel/t3-fcbccb82-658db1ba77785ec3/docs/plan/wp/WP-0071-distant-terrain-shimmer.md:315): noisy measurements leave software cost attribution unresolved. The coordinator must authorize and reserve a quiet diagnostic interval before redispatch.

R1-F1 remains blocking; R1-F2’s fix is supported. Acceptance criteria are unchanged. Only the WP changed; `git diff --check` passes.

DECISION: revise

### After round 27 (gpt-sol-xhigh, 2026-11-15)

Continue only after the coordinator satisfies the existing dispatch
prerequisite. The WP supports the builder's stop: round 26 consumed the
06:35 decision's single bounded round without retaining an improvement,
and the latest Context and Steps explicitly withhold renewed diagnostic
authorization. Current Context and the delivered inbox contain no later
authorization or quiet diagnostic reservation; the latest delivered message
remains `1794688758255938152.md`. Round 27 did not attempt the controlled
spike. The existing Steps already distinguish collected loaded samples from
unresolved software attribution, so another revision is unnecessary. This
decision does not authorize immediate builder execution.

Before redispatch, the coordinator must authorize further diagnostic work,
confirm predecessor commands have settled, assign one owner and reserve a
quiet diagnostic interval shared with WP-0061 and the other engine/game
lanes. Finish preparation builds and record executable hashes before that
interval. Then use the existing detailed harness for controlled alternating
old/correct full-look comparisons, followed by SSAO-off comparisons, with
fresh passing per-run preflights. Locate the software pooled median's
shot/frame/pass movement before selecting another correctness-equivalent
optimization. Stop on contention; do not repeat unchanged acceptance
confirmation. Neither exhausted capability nor a need for a performance
exception follows from the confounded round-26 comparisons.

R1-F1 remains BLOCKING under criterion 4 and the accepted confirmation rule:
lavapipe +1.13/+1.14/+0.48 ms includes two failures; RTX passes. Keep the
earlier valid +1.75 ms failure and exclude the conflicting round-13 second
pair. R1-F2's fixed answer addresses its defect: the historical diagnostic
patch applies to the pinned export, and the live-tree swapper and its
Makefile/README/Try it entry points are absent. Retain that answer for the
next reviewer; no further archive rewrite is needed.

Checked `git diff master --stat`, relevant production/test diffs, SPEC
contracts and saved session/verification logs. Both archive patches apply
to `df276b46ab` in memory. All six round-26 raw-log digests, three diagnostic
executable digests, 180 distinct named samples per adapter per run and their
pooled medians check; all six confirmation timing/preflight summaries match
the durable report. Restored production shader hashes and the acceptance
harness digest match. The prepared baseline still matches; the prepared
after-executable still requires repair before future acceptance timing.
An initial evaluator helper rejected stripped blank patch-context lines;
the corrected read-only check passes. No repository defect resulted.

Only this evaluation entry changed. Goal, criteria, Context, Steps,
Progress log, Review and all 33 other dirty/untracked files are unchanged;
`git diff --check` passes. No build, render, timing, functional suite or
WPO verification was repeated. Failed performance acceptance and final WPO
verification remain gates; coordinator scheduling is the next action.

DECISION: continue
### After round 27 (gpt-sol-xhigh, 2026-11-15 06:56)
Recorded the [evaluation](/home/grunclepug/code/.worktrees/oxel/t3-fcbccb82-658db1ba77785ec3/docs/plan/wp/WP-0071-distant-terrain-shimmer.md:1447). The builder correctly stopped; coordinator authorization and a quiet diagnostic reservation must precede redispatch.

R1-F1 remains blocking; R1-F2’s fix is supported. Only the evaluation section changed; `git diff --check` passes. No builds or timings ran.

DECISION: continue

### After round 28 (gpt-sol-xhigh, 2026-11-15)

Continue only after the coordinator satisfies the existing dispatch
prerequisite. The WP supports the builder's stop: round 26 consumed the
06:35 decision's single bounded round without retaining an improvement.
Current Context and the delivered inbox contain no renewed authorization
or quiet diagnostic reservation; the latest delivered message remains
`1794688758255938152.md`. Rounds 27 and 28 did not attempt the controlled
spike. Context and Steps already state the required order unambiguously;
another revision or capability escalation cannot supply coordinator action.
This decision does not authorize immediate builder execution.

Before redispatch, the coordinator must explicitly authorize further
diagnostic work, confirm predecessor commands have settled, assign one
owner and reserve a quiet diagnostic interval with WP-0061 and the other
engine/game lanes held. Record these prerequisites before dispatch rather
than sending another builder to request them. Complete any preparation
before that interval. Then use the existing detailed harness for controlled
alternating old/correct full-look and SSAO-off comparisons with fresh
passing per-run preflights. Attribute the software pooled median's actual
shot/frame/pass movement before selecting another correctness-equivalent
optimization. Stop on contention; do not repeat unchanged acceptance
confirmation or infer an unavoidable cost from the loaded round-26 runs.

R1-F1 remains BLOCKING under criterion 4 and the accepted confirmation
rule: lavapipe +1.13/+1.14/+0.48 ms includes two failures; RTX
+0.04/+0.03/+0.05 ms passes. Preserve the earlier valid +1.75 ms failure
and the exclusion of the conflicting round-13 second pair. R1-F2's fixed
answer addresses its defect: the historical diagnostic targets a pinned
export, and the live-tree swapper and its entry points are removed. Retain
that answer for the next reviewer; no further archive rewrite is needed.

Checked `git diff master --stat`, the relevant pinned-baseline diffs,
SPEC contracts and saved session/verification logs. All six round-26 raw
digests, three diagnostic executable digests, 180 distinct shot/frame
records per adapter per run and recomputed pooled medians match. All six
confirmation medians and preflights agree with the recorded failure. Both
archive patches parse. SPEC, world/composite shaders and terrain
infrastructure remain unchanged from `df276b46ab`; the acceptance harness
digest and prepared baseline executable match. The shared prepared after
path currently contains the rejected candidate executable, as its hash
confirms; restore and record the correct executable before future
acceptance timing. The separate diagnostic old/correct copies still match.

Only this evaluation entry changed; protected WP sections and all 33 other
dirty/untracked files are unchanged. `git diff --check` passes. No build,
render, timing, functional suite or WPO verification was repeated. Failed
performance acceptance and final WPO verification remain required; the
next action is the coordinator's existing authorization and reservation.

DECISION: continue
### After round 28 (gpt-sol-xhigh, 2026-11-15 07:03)
Recorded the [evaluation](/home/grunclepug/code/.worktrees/oxel/t3-fcbccb82-658db1ba77785ec3/docs/plan/wp/WP-0071-distant-terrain-shimmer.md:1512).

The builder correctly stopped. Before redispatch, the coordinator must authorize further diagnostics, assign one owner and reserve a quiet interval.

R1-F1 remains blocking; R1-F2’s fix is supported. Acceptance criteria remain unchanged. Saved evidence checks pass; `git diff --check` passes. No builds or timings ran.

DECISION: continue

## Review
### Review 1, round 20 (claude-opus-high for review, 2026-11-14 16:15)
No open findings in the ledger, so there are no rulings to make.

FINDING R1-F1 BLOCKING docs/plan/wp/WP-0071-distant-terrain-shimmer.md:298
  Basis: Acceptance criterion 4: "Frame time on the terrain walk doesn't rise by more than 1 ms (measured on a quiet machine, with the load average reported)."
  Problem: The criterion has not been met. Of the three valid quiet pairs against `df276b46ab`, the first measured lavapipe 32.25 → 34.00 ms, which is +1.75 ms with passing preflights. The other two measured +0.35 and +0.68 ms; RTX measured +0.03, +0.04 and +0.04 ms. The WP's own 15:40 decision says "Criterion 4 is **unresolved** … Merge waits for criterion 4", and the round-20 Handoff agrees. The stage means show a real, repeatable cost: composite is +0.355 to +0.384 ms in every pair and world is +0.288 to +0.618 ms, so the true delta is close to the limit, not obviously under it. Since merge waits on this criterion, PASS can't be given yet.
  Fix: In the next window the coordinator reserves, run the pre-declared rule (three fresh alternating pairs, every pair ≤ 1 ms on both adapters), and record a disposition of the +1.75 ms pair. Alternatively, retain a measured, correctness-equivalent optimization of the encoding or composite cost first.

FINDING R1-F2 BLOCKING games/demo/tests/support/street_diagnosis.py:24
  Basis: Defect reproduced on real data. Try it (`python games/demo/tests/support/street_diagnosis.py --check`) and `make terrain-diagnosis` break once this branch takes current master.
  Problem: The diagnostic pins the whole-file SHA-256 of six production sources (`renderer.rs`, `terrain.rs`, `terrain.wgsl`, `world.wgsl`, `composite.wgsl`, `tests/terrain.rs`) and swaps in whole-file replacements. Master has already changed `renderer.rs` since `df276b46ab` (a comment edit at line 1555, in b0b46b5's history). Merging that change into this branch's `renderer.rs` with `git merge-file` gives no conflict, but the hash becomes `3f0b8677…` instead of the pinned `3f89a3e7…`. So `--check` exits with "Diagnostic baseline changed: crates/oxel-render/src/renderer.rs", and the same happens after any later edit to those six files. Today the command passes only on this unmerged checkout: I ran it and it printed "Checked 6 production baselines…". A make target and Try it command that fail as soon as master moves are not a usable deliverable.
  Fix: Archive the diagnostic like the lookup experiment, as a patch applied to a `git archive df276b46ab` export rather than to the live tree. Then drop it from Try it and the Makefile, or re-pin it after the master merge and say plainly that it is pinned.

FINDING R1-F3 NON-BLOCKING docs/stability.md:764
  Basis: The review asks for every claim in changed docs to be checked against the code. This text contradicts the code this WP changed.
  Problem: It still says `make terrain-walk` checks "the ridge against regression bounds with about 10% headroom", and the table pins ridge 1.507% / 0.933% with guard 1.66% / 1.03%. `games/demo/tests/terrain.rs` now holds the ridge to 1.6% / 0.25% plus an exact near-band ratio of 15,748 / 10,691,078, and adds a reported-only street. Both the ridge baseline and the "still misses SPEC 8.6" claim are stale. The same is true of the "Against SPEC 8.6 … misses … at the ridge (0.933%)" paragraph in `docs/terrain.md:843`, which is now presented as current text.
  Fix: Update the guard table and paragraph to the current valley/ridge limits and near-band ratios. Mark the old ridge 1.507/0.933 figures as historical.

FINDING R1-F4 NON-BLOCKING docs/terrain.md:3
  Basis: Project CLAUDE.md says: "The README, SPEC.md, code, comments and commits never mention agents or AI … wpo's own files (WP files, `.orchestration/`) are the one exception."
  Problem: About 716 lines in `docs/terrain.md` and 347 in `docs/stability.md` are a round-by-round work log placed ahead of the design text. They contain orchestration narrative such as "coordinator", "WPO verification", "assigned this session sole execution ownership", "review may proceed", "merge still waits" and quiet-window scheduling. That belongs in the WP file or the support READMEs, not in engine design docs. The rule doesn't name `docs/` explicitly, so this isn't blocking.
  Fix: Move the round log to the WP Handoff or `games/demo/tests/support/*/README.md`. Leave a concise before/after table and the current guards in the docs.

FINDING R1-F5 NON-BLOCKING games/demo/tests/terrain.rs:591
  Basis: Test and tooling hygiene. These are leftovers from reverted experiments.
  Problem: `distant_mip_probe` (`make terrain-probe`, "Short turns for selecting the distant terrain mip bias") no longer has any parameter to probe, since the mip-bias levers were reverted. `street_ssao_probe` is a knockout with no target. `turn_crawl` now writes a `turn-*.png` capture as a side effect on every acceptance turn. `walk_report` also renders the street turn (about 40 s) as a report-only path, inside the Verify command.
  Fix: Remove the stale probe and its make target, or rename it. Consider leaving the street out of `walk_report`, since `terrain-street` already runs it on its own.

Checked with nothing found:
- **Shader change** (`terrain.wgsl:417-422`): byte-equivalent to `world.wgsl:744-750`, including the half-rounded normal before `surface_axes`. It matches the composite's decode at `composite.wgsl:418-420`, and a new pass for the SPEC 7.6 step 6 / 7.8 contract.
- **Unchanged files:** SPEC, `world.wgsl`, `composite.wgsl` and `oxel-terrain` match `df276b46ab`.
- **Rendered regression:** the flat/sloped test fails on the old encoding (sloped oct XY, and W holding the distance). I ran it on lavapipe and it passed (1 test, 4.56 s).
- **Walk guards:** `walk_report` checks valley/ridge at 1.6/0.25 with zero between-anchor crawl. The exact near-band ratios use u128 cross-multiplication, valley is still pinned at 116,045 / 71,938,626 and ridge is re-pinned to 15,748 / 10,691,078, matching criteria 1 and 2.
- **Determinism:** the change is render-only with no simulation input, and the round-9 full workspace pass covers the pinned dumps.
- **Goldens and near shots:** I inspected the scree before/after and island-0780 before/after. The changes are small, consistent with corrected fog and water-bottom reconstruction, with no added blur. All 17 goldens are named, with reasons, in the Handoff.
- **Try it commands:** the cargo test, `make terrain-walk` and `make terrain-street` commands exist.
- **README:** the three new make targets only. No `Cargo.toml` or `Cargo.lock` change. No agent or model names in the support files.

ORCHESTRATOR: The unchanged renderer already met the valley/ridge targets (0.950/0.170, 0.900/0.183). This WP's actual deliverable is the attachment-contract correction, which slightly worsens ridge near shimmer (re-pinned) and the street. Consider retitling the WP and restating its Goal so the merge record doesn't claim a stabilization it didn't make.

ORCHESTRATOR: The disposition of the +1.75 ms lavapipe pair, and whether the pre-declared three-pair every-pair rule is accepted, is the coordinator's decision under the 15:40 entry. R1-F1 closes only through that decision and the measurement.

ORCHESTRATOR: About 4 MB of evidence goes into `games/demo/tests/support` (whole-file source copies, a 400 KB JSON of full files, logs, PNGs). Decide whether all of it should stay in the engine repository or move to a smaller archive once WP-0091 has started from it.

VERDICT: CHANGES_REQUESTED
### Review 2, round 30 (claude-opus-high for review, 2026-11-15 07:41)
The full workspace test run is still going in the background, so the review isn't finished. Once it completes I'll check it against criterion 4's "`make test` passes" and give the rulings and verdict.

So far:

- **R1-F1:** looks resolved. The 07:15 decision rewrote criterion 4 so only RTX is gated, and RTX passes every confirmation pair (+0.04 / +0.03 / +0.05 ms).
- **R1-F2:** looks resolved. The historical diagnostic is now a patch against a `df276b46ab` export. The live-tree swapper and the `terrain-diagnosis` target are gone, and both archive patches parse.
- **New blocking finding (likely):** the WP deletes text that has nothing to do with it from the top of two docs:
  - `docs/terrain.md` loses its opening overview of `oxel-terrain` (what it generates, the determinism guarantee) and the relief image.
  - `docs/stability.md` loses the paragraph giving the measurement setup that all its numbers depend on: lavapipe version, 320x180, field of view, 60 fps, reproducibility.
  - `git diff df276b46ab -- docs/terrain.md docs/stability.md` shows both removals; the fix is to put those paragraphs back and place the new section after them.
- **Shader fix is correct:** `terrain.wgsl:417-422` matches `world.wgsl:744-750`, including the half-rounded normal, and matches what the composite decodes.
- **Other acceptance points check out:**
  - The near-band guards match criterion 2.
  - The Try it commands exist.
  - The scree before/after shots show no added blur.
- **Minor, non-blocking:** `REPORT.md:16` still says quiet performance is "unresolved", and `attribution.md:98` mentions the coordinator. The review-1 leftovers (stale `distant_mip_probe` and `make terrain-probe`, the capture `turn_crawl` writes on every turn) are still there.
### Review 2, round 31 (claude-opus-high for review, 2026-11-15 07:59)
RULING R1-F1 RESOLVED: Criterion 4 was rewritten under the 2026-11-15 07:15 exception. It now gates only RTX, and RTX passes every confirmation pair (+0.04 / +0.03 / +0.05 ms). The lavapipe limit is waived for this fix only. The failed lavapipe deltas (+1.13 / +1.14 / +0.48 ms and the earlier +1.75 ms) are still recorded in `games/demo/tests/support/REPORT.md` under "Performance disposition", and the note that software attribution is unresolved is kept. `docs/terrain.md` and `docs/stability.md` say the same thing.

RULING R1-F2 RESOLVED: Both archived patches now apply to a baseline copy of the source, not to the live tree. I exported `df276b46ab` with `git archive` into the scratchpad, and `git apply --check` passed for `street-diagnosis-from-df276b46ab.patch` and for `wp71-lookup-experiment/from-df276b46ab.patch`. The script that swapped live source files is gone, and so is `make terrain-diagnosis`. Nothing in the Makefile, README or Try it still points to them.

FINDING R2-F1 NON-BLOCKING games/demo/tests/support/REPORT.md:486
  Basis: The review checks every claim and link in changed docs. This link is broken.
  Problem: Lines 486–488 repeat the `oxel-terrain` overview paragraph and `![Shaded relief of the demo island](terrain/relief.png)`. They look left over from the round-21 doc move. Relative to `games/demo/tests/support/`, `terrain/relief.png` does not exist (`ls` fails), so the image is broken. The paragraph also has nothing to do with the evidence around it.
  Fix: Delete lines 486–488 from REPORT.md. The overview is already restored in `docs/terrain.md`.

FINDING R2-F2 NON-BLOCKING games/demo/tests/support/REPORT.md:16
  Basis: Project CLAUDE.md: "The README, SPEC.md, code, comments and commits never mention agents or AI … wpo's own files (WP files, `.orchestration/`) are the one exception."
  Problem: Files that will be committed to the engine repository still contain process narrative: "WPO verify passed in rounds 20 and 30" (REPORT.md:16) and "Under the owner's condition" (REPORT.md:269). `attribution.md` also refers to "round-9 functional and round-20 verification evidence". The rule doesn't name `tests/support/` directly, so this isn't blocking. It is the same issue as R1-F4, carried into the evidence archive.
  Fix: Remove "WPO" and the round numbers, and keep the measurement facts. For example: "Full workspace tests, docs, locked release build, pinned dumps and 17 inspected goldens passed; the terrain walk passed on the final tree."

FINDING R2-F3 NON-BLOCKING Makefile:7
  Basis: Makefile consistency. The existing targets, `terrain-walk` included, are listed in the single `.PHONY` line at Makefile:3.
  Problem: `.PHONY: terrain-street` stands alone at line 7, away from its target at line 63. `terrain-timing` and `terrain-attribution` each get their own `.PHONY` line too.
  Fix: Add the three new targets to the `.PHONY` list at line 3 and delete the separate lines.

Checked with nothing found:
- **Review-2 doc deletion (from Context):** Fixed. `git diff df276b46ab -- docs/terrain.md docs/stability.md` removes only 13 lines, and each one is an update to this WP's own numbers, guard table or historical-ridge paragraph. The `oxel-terrain` overview, the relief image and the stability measurement-setup paragraph (Mesa/LLVM, 320x180, field of view, 60 fps) are back in place, and the new sections come after them.
- **Shader:** `terrain.wgsl:417-422` is token-for-token the same as `world.wgsl:747-750`. It applies half-rounding to the octahedral normal before `surface_axes`, and the offset is `p - in.rel_pos`. That matches the decode at `composite.wgsl:412-419`. When snapping is off, `p == rel_pos`, so ZW is exactly zero, and the test asserts that.
- **Regression test:** `cargo test -p oxel-render --lib terrain_attachment_encodes_normal_and_texel_offset` passed (1 test, 2.51 s, lavapipe). The expected half bits are right: flat gives (0, 1.0) = `[0, 0x3c00]`, and the 45° slope gives (-0.5, 0.5) = `[0xb800, 0x3800]`.
- **Walk guards (criteria 1 and 2):** Valley and ridge are both held to 1.6 / 0.25 with zero crawl between re-anchors. The near-band ceilings compare exact u128 cross-products: 116,045 / 71,938,626 and 15,748 / 10,691,078. The street is report-only and has no pinned ceiling. `turn_crawl_with_ssao(…, true)` builds the same renderer as the old `renderer(gpu, HEADLESS_VIEW, false)`.
- **Goldens (criterion 3):** I diffed all 17 changed goldens against `df276b46ab` and looked at the two with the largest changes:
  - **terrain-overview:** The old frame had wrongly fogged patches on the mesa face, the symptom of the old W channel carrying `length(p)`. The new frame is clean, and its shoreline and water-bottom edges change as expected.
  - **exact-water-river:** The river bed's broken top patch is fixed.
  - **Other terrain goldens:** terrain-valley changes by at most 11 levels and foliage-impostor by at most 7.
  - **Near shots:** The scree before/after shots are visually identical, with no added blur.
- **Docs:** SPEC 8.6:814 sets the outdoor bounds at 1.6% / 0.25%, so "meets SPEC 8.6's outdoor bounds" is correct. All 17 goldens are named. Every changed link resolves except the one in R2-F1. The README's new make targets exist. `git diff --check` passes, and the support directory is 524 KB.
- **Determinism:** The change is render-only. Simulation and dumps are untouched, and SPEC.md, `world.wgsl`, `composite.wgsl` and `oxel-terrain` are unchanged since `df276b46ab`.
- **Not re-run:** `make test`, the terrain walk and the timings. The only change since the round-9 full workspace pass is round 31's test-only removals, which round 31's workspace Clippy (all targets) and WPO verify cover.

ORCHESTRATOR: README.md:288 and the `walk_report` comment name "WP-0089" in the README and in code. That is harmless, but it ties shipped text to the planning ledger. Consider wording it as "the street stability follow-up".

VERDICT: PASS

## Try it

```sh
cargo test -p oxel-render terrain_attachment_encodes_normal_and_texel_offset
make terrain-walk
make terrain-street
make terrain-attribution # optional cost diagnostic, full look then SSAO off
```

The attachment regression checks flat/sloped terrain with snapping on and
off. The full walk checks valley/ridge 1.6% crawl / 0.25% shimmer, zero
between-anchor crawl and the exact near-band guards. Captures and the
report appear in target/terrain-walk. Street is the independent unchanged
WP-0089 report. Historical experiments use disposable pinned source
exports as documented in games/demo/tests/support/README.md.

The optional attribution prints the pooled median and 180 named frame/pass
samples per adapter per mode after sampling. It establishes no acceptance
result; retain its output when diagnosing cost.

## Handoff

### Round 31: restore documentation context and remove stale probe

Read the complete 2,996-line request in chunks, including truncated spans.
Followed the latest review-2 direction: restored the terrain overview and
relief image and the stability measurement-setup paragraph byte-for-byte
from df276b46ab, before the new attachment sections. The remaining doc
diff updates this WP's attachment results and terrain guards only.

Corrected REPORT.md's stale unresolved performance disposition and made
the attribution conclusion neutral, preserving all failed software values
and unresolved software attribution. Removed distant_mip_probe, its
terrain-probe Make target and the unconditional first-frame turn capture.
The independent street report, paths, metrics and acceptance timing
functions remain unchanged. No production shader, golden, SPEC or version
change; no new performance measurement or attribution run.

Fresh WPO verification PASSED and set status to review: workspace lint,
complete renderer tests and docs, full terrain walk (1 passed, 258.91 s),
format check and workspace Clippy. Valley/ridge reproduce 0.927/0.148%
and 0.899/0.183%, near shimmer 100246/71938626 and 15748/10691078,
with zero between-anchor crawl. Street remains 3.172/1.220%, report only.
Loaded walk timings are excluded from performance acceptance; the RTX
confirmation and accepted software exception remain unchanged.

Post-verification git diff --check passes, and the archived diagnosis
patch parses. Try it still names the retained regression, full walk and
street report. Full workspace/build/dump evidence remains the unchanged
round-9 evidence; no new full workspace or release build is claimed.
No commit, push, version bump or reviewer was started.

### Round 30: accepted software timing exception

Read the complete 2,931-line request, including all truncated spans and
the final access contract. The 07:15 decision supersedes the pending
diagnostic interval and further confirmation steps: no more timing or
attribution is authorized or needed for this WP. Production code, shaders,
SPEC, goldens and timing inputs are unchanged. Reuse round-9 full workspace,
locked release build and dump evidence; run fresh WPO verification now.

Answer R1-F1 through the finding ledger as the accepted exception to the
lavapipe delta limit, not a measured performance fix. Preserve +1.13 /
+1.14 / +0.48 ms and the earlier +1.75 ms failure; keep the conflicting
round-13 second pair excluded. RTX passes at +0.04 / +0.03 / +0.05 ms.
Software full-look cost attribution remains unresolved. RTX SSAO knockout
supports a cost from correct-data SSAO. SPEC 2's software budget is unchanged
and WP-0061 owns meeting it with the corrected renderer. R1-F2 retains
its pinned-export archive fix. Updated terrain/stability docs and the
compact report to state this disposition without altering measurements.

Try it remains the attachment regression, full valley/ridge walk and
independent street report; optional attribution is diagnostic only.
Fresh WPO verification PASSED and set status to review: make lint,
complete renderer tests and docs, make terrain-walk (1 passed, 261.19 s),
workspace format check and workspace Clippy. Valley/ridge reproduce
0.927/0.148% and 0.899/0.183%, near shimmer 100246/71938626 and
15748/10691078, with zero between-anchor crawl. Street remains
3.172/1.220%, report only. Loaded timing printed by this functional walk
is excluded from performance acceptance. Full workspace/build evidence
is reused from round 9; no new full workspace or release build is claimed.

Verifier fixers normalized trailing whitespace in the historical diagnosis
patch and EOF in attribution.md. The patch still parses with git apply
--stat; git diff --check passes. No measurement values or production
inputs changed. Verification log remains in the WP run session-verify.log.
No timing children remain; no version bump, commit, push or reviewer started.

### Round 29: renewed diagnostic authorization remains absent

Read the complete 2,899-line UTF-8 request, rereading truncated spans,
and checked current Context, Steps and the main-checkout inbox. The latest
delivered instruction remains `1794688758255938152.md`. No renewed
diagnostic authorization, predecessor-command settlement, sole owner or
quiet diagnostic reservation is recorded. The after-round-28 evaluation
explicitly requires those actions before dispatch; its continue decision
does not authorize immediate execution.

Recorded a real-progress heartbeat after these checks. No builds, renders,
knockouts, timings or unchanged validation ran. Criterion 4 still fails
lavapipe confirmation (+1.13/+1.14/+0.48 ms); R1-F1 remains open and
R1-F2 retains its fixed answer. WPO verification was not repeated on the
unchanged unanswered blocker. Production and measurement evidence remain
unchanged.

Blocked on coordinator authorization and scheduling. Before redispatch,
authorize further diagnostics, settle predecessor commands, assign one
owner and reserve the separate quiet diagnostic interval with WP-0061
and the other engine/game lanes held. Prepare and hash executables before
the interval; repair the prepared after-executable before future acceptance
timing. Do not dispatch another prerequisite-only round.

### Round 28: coordinator diagnostic prerequisite still absent

Read the complete 2,803-line UTF-8 request, including truncated spans,
then checked current Context, Steps and the main-checkout inbox. The latest
delivered instruction remains `1794688758255938152.md`. No renewed
diagnostic authorization, predecessor-command settlement, sole execution
owner or quiet diagnostic reservation has been recorded after round 26
consumed the bounded authorization. The after-round-27 evaluation explicitly
requires these coordinator actions before redispatch and does not authorize
immediate execution.

Recorded a real-progress heartbeat after those checks. No build, render,
knockout, timing or unchanged functional validation was started. Production
and evidence remain unchanged. Criterion 4 still fails on lavapipe
(+1.13/+1.14/+0.48 ms); R1-F1 remains open and R1-F2 retains its fixed
answer. WPO verification was not repeated on the unchanged unanswered
blocking finding.

Blocked on coordinator authorization and scheduling. Authorize further
diagnostic work, settle predecessor commands, assign one owner and reserve
the separate quiet diagnostic interval shared with WP-0061 and the other
engine/game lanes before redispatch. Prepare and hash executables before
that interval; repair the invalidated prepared after-executable before
future acceptance timing. Then collect controlled full-look and SSAO-off
comparisons using the existing detailed harness. Do not dispatch another
prerequisite-only round or repeat unchanged acceptance confirmation.

### Round 27: quiet diagnostic prerequisite remains unrecorded

Read the complete 2,712-line UTF-8 request, continuing every truncated
span, and checked current Context, Steps and the main-checkout inbox.
The latest delivered message remains `1794688758255938152.md`; no newer
authorization, predecessor-command settlement, sole execution owner or
quiet diagnostic reservation is recorded. The after-round-26 revision
explicitly does not renew the consumed 06:35 bounded-round authorization.

Recorded a real-progress heartbeat after the context and prerequisite
checks. No build, render, knockout, timing or unchanged functional check
was started. Production and measurement evidence remain unchanged.
Criterion 4 still fails on lavapipe (+1.13/+1.14/+0.48 ms); R1-F1 stays
open and R1-F2 retains its fixed answer. WPO verification was not repeated
with the same unanswered blocking finding.

Blocked on coordinator authorization and scheduling. Before redispatch,
authorize further diagnostic work, confirm predecessor commands settled,
assign one owner and reserve a separate quiet diagnostic interval with
WP-0061 and other engine/game lanes held. Prepare and hash diagnostic
executables before that interval, then collect the controlled full-look
and SSAO-off comparisons required by Steps. Repair the invalidated prepared
after-executable before future acceptance timing. Do not dispatch another
prerequisite-only round or repeat unchanged acceptance confirmation.

### Round 26: bounded attribution and rejected fixed-index candidate

Read the entire request and followed the newer 06:35 coordinator decision:
window 3 closed, predecessor commands settled, this session sole owner,
loaded diagnostic interval authorized. Added shot/frame/pass records in a
separate ignored timing harness; production `times` and `timing_report`
remain byte-identical to the prepared baseline. Nine shots, one warm-up,
twenty measured frames, original adapters and 6000/12000 m views retained.
All recording happens after sampling. `make terrain-attribution` runs the
current full-look and SSAO-off cases serially.

Completed old/corrected producers with the full look, then SSAO off on
both. Every run retains 180 samples per adapter. RTX composite mean delta
falls from +0.048 ms full-look to +0.008 ms SSAO-off. Software SSAO-off
median delta is +0.417 ms, world/composite mean deltas +0.158/-0.006 ms.
Software full-look comparison has severe load variation (old ridge and
valley-dusk medians 224.744/176.192 ms); it cannot identify a causal SSAO
cost or explain the historical quiet failures. The report identifies the
shots and exact frame samples straddling each pooled median and preserves
per-shot stage deltas; stage means are never added to explain medians.

Tested one formula-preserving fixed-index SSAO expansion to expose fixed
tap calculations to constant folding. Candidate versus adjacent corrected
control medians: software 48.309/36.028 ms (+12.281); RTX 1.612/1.394 ms
(+0.218). No demonstrated improvement; candidate rejected. Both shaders
are restored, composite byte-identical to df276b46ab; no production
optimization remains. This does not prove the cost unavoidable or exhaust
other implementations. No new acceptance timings or unchanged confirmation
sequence ran. Criterion 4 remains failed, R1-F1 open, R1-F2 answer retained.

All six diagnostic measurements pass as measurements (1 passed, 0 failed
each). `make fmt lint TARGET_MAX=64` passes (Clippy 2.67 s); diff check and
unchanged production timing-function checks pass. No production render or
simulation change is retained, so round-9 functional/round-20 verification
evidence is reused; no new full-workspace test or acceptance pass claimed.
Diagnostic builds replaced the shared test executable: the old prepared
after-executable hash is invalidated and must be repaired before timing.

Compact durable evidence: `games/demo/tests/support/attribution.md`, linked
from terrain documentation and archive README; includes every result,
per-shot tables, median identities, executable/source/raw-log hashes and
limitations. Raw logs, candidate source, binaries and build logs stay at
`target/wp71-attribution26` and are excluded from the repository. Original
patches and four PNGs remain unchanged; no extra binary evidence retained.

Blocked at the explicit 06:35 stop boundary after no measured improvement.
Coordinator must decide an exception or authorize further bounded work;
reliable software full-look attribution would need a separate reserved
diagnostic interval. Do not repeat unchanged acceptance confirmation.
WPO verification remains blocked by unanswered R1-F1; no finding is marked
fixed without passing performance evidence.

Final WPO verify exited 1 before running checks: "Unanswered: R1-F1".
No finding was falsely answered to bypass that gate.

### Round 25: dispatch prerequisite remains unsatisfied

Read the entire 2,552-line request, including all truncated spans, then
checked current Context, Steps and the main-checkout delivered inbox.
The latest delivered instruction is still `1794688758255938152.md`.
There is no recorded window-3 closure, predecessor-command settlement,
sole attribution owner or explicit diagnostic timing authorization. The
after-round-24 evaluation expressly withholds authorization from this
dispatch and requires the coordinator to supply those records first.

Recorded a real-progress heartbeat after these checks. No builds, renders,
knockouts, timings or unchanged functional checks were started. Production
and saved evidence are unchanged. Criterion 4 still fails on lavapipe
(+1.13/+1.14/+0.48 ms); R1-F1 remains open and R1-F2 retains its archive
fix. WPO verification is not repeated inside the unclosed interval with
the blocking finding unanswered.

Blocked on the explicit coordinator prerequisite. Close window 3, confirm
predecessor commands settled, assign one execution owner and authorize
diagnostic timing after preparation builds. Then perform the scoped
shot/frame/pass attribution. Do not dispatch another prerequisite-only
round; this builder cannot supply coordinator authorization.

### Round 24: coordinator prerequisite still absent

Read the complete 2,468-line request, continuing truncated output in
chunks, and checked current Context, Steps and the main-checkout inbox.
No window-3 closure, predecessor-command settlement, sole attribution
owner or diagnostic timing authorization is recorded. The latest delivered
instruction remains `1794688758255938152.md`. The after-round-23 evaluation
explicitly says its continue decision does not authorize diagnostic work.

Recorded a progress heartbeat after the context checks. No build, render,
knockout, timing or unchanged functional validation was started. Production
and saved evidence remain untouched; `git diff --check` passes. Criterion 4
still fails on lavapipe (+1.13/+1.14/+0.48 ms); R1-F1 remains open and
R1-F2 retains its archive fix. WPO verification was not repeated inside
the unclosed interval with the blocking finding unanswered.

Blocked on the explicit coordinator prerequisite. Before redispatch,
record window 3 closure, confirm prior commands settled, assign one owner
and authorize diagnostic timing after preparation builds. Then perform
the specified shot/frame/pass attribution spike. Do not dispatch another
prerequisite-only round or repeat unchanged acceptance timings.

### Round 23: diagnostic execution prerequisite remains unrecorded

Read the complete 2,370-line UTF-8 request, including every truncated
span, and checked the current Context, Steps and delivered inbox. No
closure of window 3, confirmation of predecessor-command settlement,
assignment of one attribution owner or authorization of a diagnostic
timing interval is recorded. The latest delivered instruction remains
`1794688758255938152.md`, predating window 3. The after-round-22 revision
explicitly requires these coordinator actions before another dispatch;
this dispatch does not supply them.

Recorded a progress heartbeat after those checks. No build, render,
diagnostic knockout, acceptance timing or unchanged functional validation
was started. Existing production and evidence are untouched. Criterion 4
still fails the accepted confirmation rule on lavapipe (+1.13/+1.14/+0.48
ms); R1-F1 remains open. R1-F2 retains its existing archive fix answer.
WPO verification was not repeated while its blocking finding remains open
and the timing interval has no recorded closure.

Blocked on the explicit coordinator prerequisite, not implementation
difficulty or a new design decision. Close window 3, confirm predecessor
commands have settled, assign one execution owner and authorize a separate
diagnostic timing interval after preparation builds. Then that owner adds
shot/frame/pass records and compares old/corrected producers with the full
look and with SSAO disabled on both, as Steps require. Do not dispatch
another prerequisite-only round or repeat unchanged confirmation timings.

### Round 22: quiet window 3 confirmation fails

Read the complete 2244-line request. The 05:53 reservation assigns this
session sole ownership. Checked both prepared executable SHA-256 values
against round 17 and checked the harness digest and exact equality of
the baseline/after times and timing_report functions. No build, sweep,
production change, unrelated render or diagnostic knockout ran.

Completed all six alternating runs in this session, each preceded by its
own passing fresh preflight. Original adapters, nine shots, twenty frames,
6000/12000 m view distances and pooled median metric are unchanged.

| Pair | Lavapipe baseline / after / delta ms | RTX baseline / after / delta ms |
|---|---|---|
| 1 | 31.72 / 32.85 / +1.13 | 1.36 / 1.40 / +0.04 |
| 2 | 31.41 / 32.55 / +1.14 | 1.36 / 1.39 / +0.03 |
| 3 | 31.91 / 32.39 / +0.48 | 1.35 / 1.40 / +0.05 |

Criterion 4 FAILS the accepted every-pair <=1 ms confirmation rule on
lavapipe. R1-F1 remains open and this WP must not merge. The original
+1.75 ms failure remains valid evidence; neither it nor either new failure
is excluded, averaged away or retried. Fresh CPU busy spans 0.22–0.47%;
load averages and complete measured outputs are retained in the compact
support REPORT.md. All six measurement tests passed as measurements;
they do not assert the performance gate.

Lavapipe world stage-mean deltas are +0.475 / +0.256 / +0.666 ms;
composite deltas are +0.379 / +0.387 / +0.378 ms. These reproduce a
consumer cost and variable world cost, but means do not add up to pooled
median deltas or identify per-shot/SSAO causes. No new optimization is
claimed. Raw logs, individual preflights and checked-hashes.json remain
under target/wp71-confirmation-round22; their compact durable record is
games/demo/tests/support/REPORT.md. Previously retained patches and four
linked PNGs are unchanged; no new binary evidence was added.

All timing children exited. Stopped per window-3 instruction to log the
three pairs and verdict and stop; WPO verify belongs outside this interval
and was not run. Blocked at this explicit coordinator stop boundary,
with a measured performance failure rather than a missing reservation.
Coordinator must close the interval and direct the next scoped cost work;
another unchanged confirmation sequence is not justified. Round-9
functional and round-20 verification evidence remains unchanged. No
version bump, commit, push or reviewer was started.

### Round 21: archive and review corrections

R1-F2: removed the production-source hash runner and terrain-diagnosis
Make target/README/Try it entry. Archived the historical diagnostic as a
unified patch against df276b46ab. Applied it to a clean git archive export;
all seven generated files match exact historical diagnostic bytes. Current
master edits no longer affect reproduction, and production is never swapped.

Slimmed support to two unified patches (lookup and historical diagnosis),
one compact measurement report, one archive README and four explicitly
linked scree/ridge before/after PNGs. Full original evidence is preserved
locally at target/wp71-round21-evidence. No production renderer or timing
harness input changed. Docs now show the current guards and before/after
table; historical round logs remain in this Handoff instead of preceding
the engine documentation. R1-F3/R1-F4 are also addressed.

Retained support is 508 KiB on disk (under 1 MB). Both archived patches
apply cleanly to separate df276b46ab source exports. Prepared baseline
and after executable SHA-256 values and the timing harness hash still
match round 17. All changed documentation links resolve; diff check passes.

R1-F1 remains open. The 16:20 coordinator disposition accepts the declared
three fresh pairs / every pair <=1 ms confirmation rule, retaining the
earlier +1.75 ms as unexplained pre-confirmation evidence if all pass.
No renewed quiet reservation is recorded, so no timings were run. Prepared
binary hashes and harness must be checked before the confirmation window.
No new production validation is needed for these archive/documentation
changes; round-9 functional and round-20 verify evidence remains applicable.

Round-21 WPO verify exits 1 before running checks: unanswered BLOCKING
finding R1-F1. R1-F2 is recorded fixed. Status blocked on the external
coordinator reservation for the accepted confirmation sequence; no timing
child, build or render was started this round. Reserve the window shared
with WP-0061, then use the checked prepared executables directly. Do not
repeat archive preparation or functional validation merely to wait for it.


### Round 20: window closed; verification authorized

Read the complete 2,089-line UTF-8 request and the newer current Context.
The coordinator's 15:40 decision closes window 2, assigns this session sole
ownership, forbids new timings before another reservation, and explicitly
authorizes WPO verification with criterion 4 unresolved. No production
inputs changed and no new timing or diagnostic knockout was run.

Analyzed all six valid logs and the unchanged timing function. The first
lavapipe contract median is 1.26/1.12 ms above the later contract medians;
the first baseline differs from later baselines by -0.14/+0.05 ms. The
large delta moves mainly with the contract run. World mean increases are
0.618/0.335/0.288 ms; composite increases are 0.384/0.369/0.355 ms.
These means do not sum to pooled median deltas or isolate encoding/SSAO.
The harness discards per-shot samples; the saved logs have no shot labels
or individual pass samples, so the requested shot-level attribution cannot
be recovered. No outlier exclusion is supported. Full analysis is recorded
in docs/terrain.md and linked from docs/stability.md.

Confirmation rule declared before any new measurement: three fresh
alternating baseline/after pairs on both original adapters in the next
coordinator-reserved window; every pair's unchanged pooled nine-shot
median delta must be at most 1 ms on each adapter. Keep the prepared inputs,
views and settings unchanged, require fresh passing per-run preflights,
retain every result, and stop on contention without retrying completed
failures. Three pairs match existing replication; the every-pair rule
avoids selecting a statistic after seeing variation. The historical
+1.75 ms failure remains evidence regardless of future outcomes; review
must resolve its disposition before merge. No new reservation is assumed.

Round-9 functional evidence is reused because production inputs are
unchanged. WPO verification PASSED and set status to review: make lint,
cargo test -p oxel-render, make terrain-walk (464.19 s), workspace format
check and workspace Clippy all pass. Fresh valley/ridge counts match round
9, including both exact near guards and zero between-anchor crawl. Street
remains an independent WP-0089 target miss. Shared-load frame times from
this functional check are excluded from performance acceptance.

Verifier fixers normalized two archived patches, EOFs in 42 evidence files,
and Rust formatting in two historical support fixtures. Afterward the
six-source historical baseline/replacement check passes and both archived
patches parse with git apply --stat. No timing values were changed. No
version bump, commit, push or reviewer was started. Criterion 4 remains
unresolved; review may proceed under the coordinator authorization, but
merge must wait. Next action is coordinator/review disposition of the
historical failure and a new reserved confirmation window under the rule
above, not another unchanged timing run outside a window.

### Round 19: coordinator transition still unrecorded

Read the entire 2,008-line UTF-8 request, continuing every truncated span,
and checked current Context, Steps and the delivered coordinator inbox.
The latest delivered instruction remains `1794688758255938152.md`.
No end of window 2, predecessor timing-child settlement or sole owner for
outside-window cost attribution is recorded. The after-round-18 evaluation
expressly requires that transition before redispatch; its continue decision
does not authorize execution.

Recorded a progress heartbeat after the context and prerequisite checks.
No build, render, diagnostic knockout or repeated functional validation
was started. Production and saved evidence are unchanged; all three valid
pairs remain retained, including the +1.75 ms lavapipe failure. The
conflicting round-13 second pair remains excluded. `git diff --check`
passes; performance acceptance and WPO verification remain pending.

Blocked on coordinator action: record window 2 release, confirm predecessor
timing children have settled and assign one execution owner for the scoped
cost attribution. Do not redispatch another prerequisite-only builder round.

### Round 18: window-release prerequisite still absent

Read the complete 1,925-line UTF-8 request, including the final access
contract, and checked current Context, Steps and the delivered coordinator
inbox. No release of window 2 or assignment for outside-window cost
attribution is recorded. The latest delivered instruction remains
`1794688758255938152.md`. The after-round-17 revision expressly requires
coordinator release and predecessor-child settlement before dispatch;
this dispatch does not supply that confirmation.

Recorded a progress heartbeat after these checks. No builds, renders,
diagnostic knockouts or repeated functional checks were started. All three
valid timing pairs remain retained, including the +1.75 ms lavapipe failure;
the conflicting round-13 second pair remains excluded. Production inputs
and round-9 functional evidence are unchanged. WPO verification remains
pending outside the timing interval.

Blocked on coordinator action: record the end of window 2, confirm prior
timing children have settled and assign one owner to the scoped contract-only
cost attribution. Do not dispatch another prerequisite-only round. After
release, attribute producer and corrected-data consumer costs using all
three valid pairs and any necessary per-shot/pass samples, as Steps require.

### Round 17: two additional quiet alternating pairs

Continuation checked the complete request, current Context, delivered inbox
and all four preserved timing logs/preflights. No later release of window 2
is recorded. The requested sequence is already complete, so no timing,
build or verification was repeated. Status is blocked on the coordinator
releasing the timing interval and directing the next action on the retained
+1.75 ms failure; the 15:13 instruction explicitly requires logging and
stopping here. WPO verification remains required outside that interval.
The two new passing pairs do not waive the earlier failure.

The coordinator settled the predecessor continuations at 15:13 on
2026-11-14, continued exclusive window 2 and assigned this session sole
execution ownership. Both prepared executable hashes and identical timing
functions match round 9. No build, sweep or unrelated render ran.

| Run | Load 1 / 5 / 15 | Fresh CPU busy | Lavapipe median / worst ms | RTX median / worst ms |
|---|---|---|---|---|
| Baseline 2 | 0.262 / 0.363 / 3.741 | 0.31% | 32.39 / 53.30 | 1.36 / 2.30 |
| Contract-only 2 | 0.667 / 0.470 / 3.581 | 0.28% | 32.74 / 52.81 | 1.40 / 2.10 |
| Baseline 3 | 2.043 / 0.948 / 3.534 | 0.31% | 32.20 / 51.92 | 1.36 / 1.98 |
| Contract-only 3 | 1.326 / 0.956 / 3.372 | 0.25% | 32.88 / 55.19 | 1.40 / 2.10 |

All three valid pairs, including round 13: lavapipe deltas **+1.75,
+0.35, +0.68 ms**; RTX **+0.03, +0.04, +0.04 ms**. The two additional
pairs meet the unchanged 1 ms limit individually; the earlier valid failure
is retained and is not waived or averaged away. The conflicting round-13
second pair stays excluded. No unconditional performance acceptance is
claimed. All four measurement tests pass (53.81, 54.00, 53.95, 54.07 s).

Lavapipe world/composite stage means for these four runs are respectively
32.281/2.053, 32.616/2.422, 32.431/2.094, 32.719/2.449 ms. Stage means
are diagnostic leads and do not sum to total median deltas. Original
adapters, nine shots, 20 frames each, 6000/12000 m views and settings stay.

[Round-17 evidence](../../../games/demo/tests/support/wp71-contract-validation/quiet-round17/)
preserves every fresh preflight, measurement and checked hash separately.
Production and round-9 functional evidence are unchanged. Stopped after
the requested timing sequence per coordinator settlement. WPO verification
belongs outside this window and remains pending; no island check was run.


### Round 16: execution-owner settlement still required

Read the complete UTF-8 round-16 request in chunks and checked the current
WP and delivered coordinator inbox. No settlement of both round-13
continuations and child commands, closure of window 2, or sole execution
owner is recorded. The latest delivered instruction remains
`1794688758255938152.md`. The after-round-15 evaluation explicitly requires
coordinator settlement before redispatch; this dispatch does not supply it.

Recorded a real-progress heartbeat after these checks. No build, render,
diagnostic knockout or repeated functional validation was started; retained
production and evidence are unchanged. The valid lavapipe pair still fails
criterion 4 by +1.75 ms, the conflicting second pair remains excluded, and
WPO verification remains pending. Coordinator must record the settlement
and assign one owner before the scoped cost-attribution spike can proceed.
Do not dispatch another prerequisite-only round.

### Round 15: coordinator execution-owner prerequisite still absent

Read the entire round-15 request, continuing truncated output in chunks,
and checked the current WP and coordinator inbox. The latest delivered
message remains `1794688758255938152.md`; no settlement of both round-13
continuations and their child commands, end of window 2, or sole execution
owner is recorded. The after-round-14 evaluation explicitly says that its
continue decision does not waive this prerequisite or authorize immediate
redispatch. This builder cannot supply that coordinator confirmation.

No build, render, diagnostic knockout or repeated functional validation was
started. Recorded a real-progress heartbeat after completing the context
and prerequisite checks. Existing production changes and evidence are
untouched. The first valid pair still fails criterion 4 on lavapipe by
+1.75 ms; the conflicting second pair remains excluded. WPO verification
remains pending and was not run with acceptance incomplete.

Coordinator action required before another builder dispatch: settle both
predecessors and their child commands, record the transition out of window
2 and assign one execution owner. Then run the already-scoped cost
attribution outside acceptance timing. Do not repeat this prerequisite-only
dispatch; a new quiet reservation belongs after attribution and preparation.

### Round 14: execution-owner prerequisite not recorded

Read the complete round-14 request, the current WP and coordinator inbox.
The latest delivered coordinator message is still `1794688758255938152.md`;
there is no recorded settlement of the overlapping round-13 continuations,
assignment of one execution owner, or transition out of window 2. The new
coordinator prerequisite in Steps remains unchecked. This dispatch alone
does not establish that predecessor commands have settled.

No build, render, diagnostic knockout, functional rerun or acceptance timing
was started. Production sources, goldens and saved evidence remain unchanged.
The first valid contract-only pair still fails software criterion 4 by
+1.75 ms; the conflicting second pair remains excluded. WPO verification
was not run, and no performance acceptance is claimed.

Blocked on the explicit coordinator prerequisite, rather than a request
for another timing-only reservation. Settle both old continuations and
their child commands, record the end of window 2 and assign one execution
owner. That owner can then perform the required contract-only cost
attribution outside acceptance timing, separating producer encoding from
corrected-data consumer work, especially SSAO. A new exclusive window is
required only after that work and any resulting validation are complete.

### Round 13: quiet timing stopped at rejected third preflight

Window 2 reservation satisfies the coordinator prerequisite. Verified both
prepared executable hashes against local and durable round-9 records,
the saved harness digest and byte equality of the actual times and
timing_report functions. The first hash check used the wrong suffix boundary;
corrected that check to the documented recording method before any render.
No build, sweep or unrelated render was started.

Baseline 1: lavapipe 32.25 ms median / 51.94 worst, RTX 1.36 / 2.31;
load 0.188 / 2.104 / 18.232, CPU busy 0.31%. Contract-only 1:
lavapipe 34.00 / 53.78, RTX 1.39 / 2.79; load 2.791 / 2.519 /
17.282, CPU busy 0.37%. Original adapters, nine shots, 20 frames each,
6000/12000 m views and settings unchanged. Measurement tests pass in
54.18/54.27 s. Lavapipe delta +1.75 ms FAILS the unchanged 1 ms gate;
RTX +0.03 ms passes for this first pair.

Baseline 2 preflight rejects contention at CPU busy 12.49%, load
1.688 / 2.254 / 16.265. A concurrent continuation had independently passed
a preflight (CPU 0.28%, load 1.748 / 2.275 / 16.348) and started baseline 2,
then after 2, before discovering this rejection and conflicting writes.
The third preflight file was overwritten by the rejecting continuation.
Both second-pair logs are excluded from acceptance; after 2 was terminated
by its exact child PID when the conflict was discovered. No retry follows.
The coordinator must reserve another exclusive window before the remaining
pair; no complete quiet acceptance or island budget pass is claimed.
WPO verification remains pending and was not run inside this timing window.
Round-9 functional evidence, production sources, SPEC and goldens unchanged.

Original logs, preflights and checked executable/harness hashes are preserved
separately under games/demo/tests/support/wp71-contract-validation/quiet-round13.
Both docs tables now report this partial contract-only result separately
from rejected lookup timings. Prepared baseline artifacts remain available
for the rescheduled pair; no cleanup invalidated them. Status blocked on
external scheduling after contention. No commit, version bump or review.

### Round 12: renewed reservation still absent

Read the entire round-12 request, current reservation entries and coordinator
inbox. The latest delivered instruction remains
`1794688758255938152.md`: prepare, report readiness and stop until the
coordinator records exclusivity and a preflight. No renewed reservation is
recorded. Round-9 preparation and functional evidence remain the handoff;
no build, render, repeated functional suite or timing was started here.
`git diff --check` passes.

Blocked on the coordinator prerequisite. Before another builder dispatch,
confirm exclusivity with WP-0061 and all other engine/game lanes, settle
stale continuations, and record the renewed window and preflight. Then run
the prepared alternating timings with fresh per-run preflights, followed
by WPO verification outside the timing interval. Both gates remain pending.

### Round 11: coordinator prerequisite remains unsatisfied

Read the entire round-11 request and checked the current WP and coordinator
inbox. No renewed exclusive quiet-window reservation or preflight is
recorded; the latest delivered instruction still requires stopping after
preparation until the coordinator records that reservation. The reopened
coordinator prerequisite therefore remains incomplete. No build, render,
functional rerun or timing was started. Round-9 functional evidence and
prepared artifacts remain the handoff for the next reserved window.

Blocked on coordinator scheduling, not implementation or a design decision.
Confirm exclusivity with WP-0061 and the other engine/game lanes, settle
stale continuations, and record the reservation and preflight before another
builder dispatch. Then perform the four alternating prepared timing runs
and required WPO verification. Neither pending gate is claimed complete.
`git diff --check` passes; no production, SPEC, golden or version changed.

### Round 10: coordinator reservation still required

Read the complete round-10 request and current WP. The latest delivered
coordinator instruction and round-9 evaluation require a renewed exclusive
quiet window before timing; no subsequent reservation is recorded. Logged
the scheduling request with WPO. No build, render, unchanged experiment or
functional suite was started. The prepared executable paths and harness
hash remain recorded in target/terrain-quiet; round-9 functional evidence
is unchanged. `git diff --check` passes.

Blocked only on that external scheduling dependency. Once the coordinator
records exclusivity shared with WP-0061, alternate the prepared baseline
and contract-only executables twice, with a fresh passing preflight for
each run on both adapters. Preserve those results separately from the
rejected lookup evidence, report the deltas against the unchanged 1 ms
limit, then run WPO verify outside the timing interval. Neither remaining
gate is claimed complete. No production, SPEC, golden or version change
was made in this round.

### Round 9: ready for quiet timing

Fresh complete `make test build TARGET_MAX=64` passes every workspace
target and documentation test, then the locked release build (41.03 s).
Headless integrations: 10 passed in 605.72 s, including simulation
isolation, fresh-process goldens and save/load continuity. Both island
tests pass, including the pinned unchanged replay dump. Five terrain
fixtures and the rendered flat/sloped attachment regression pass. All
renderer suites and three tool crawl regressions pass. Final
`make fmt-check lint TARGET_MAX=64` and `git diff --check` pass.

Fresh full walk passes (1 test, 241.63 s): valley 0.927% crawl / 0.148%
shimmer, near 100246 / 71938626; ridge 0.899% / 0.183%, near 15748 /
10691078. Both current exact near guards pass; all between-anchor crawl
counts are zero. Independent street report passes as a report (40.97 s),
3.1719% / 1.2197%, with zero between-anchor crawl. This remains an
unchanged WP-0089 target miss, not a WP-0071 gate.

The contract-only terrain-valley reference is restored. Inspected all
17 retained changed golden pairs, named with reasons in Round 2, and
the fresh scree/ridge before/after captures: near detail remains sharp.
The six checked production/restoration hashes pass, with exact historical
diagnostic replacements unchanged. No production renderer, metric, SPEC
or version change was made in this round.

[Durable fresh evidence](../../../games/demo/tests/support/wp71-contract-validation/README.md)
contains the full workspace/build, golden, walk and street logs, report,
before/after scree/ridge captures and executable/harness hashes. The
rejected lookup and its performance evidence remain separately preserved
under tests/support/wp71-lookup-experiment for WP-0091.

The inherited Python runner exited while its make child remained active;
the queued walk therefore overlapped workspace tests. A later waiting
wrapper also exited 143 without stopping make. Reattached to the exact
make PID without restarting workspace tests. No sweep failure occurred.
All shared-load timings are excluded from performance acceptance.

Baseline df276b46ab is exported at target/wp71-baseline/src and built
release/locked with eight jobs into target/wp71-baseline/target. Both
baseline and contract-only release timing executables are ready, with
paths and SHA-256 hashes under target/terrain-quiet. Their times function
is byte-identical. Initial baseline preparation failed on a dangling doc
comment in the old helper; corrected the helper and both builds pass.
The baseline export is retained for the next reserved window.

Ready for quiet timing. Stopped as the coordinator requested, pending
its exclusive reservation shared with WP-0061 and fresh preflights.
Do not run builds or other renders in that window. Alternate baseline
and contract-only timing twice on both adapters against the unchanged
at-most-1-ms limit; preserve new evidence separately from the historical
lookup failure. Then run required WPO verify outside the timed interval.
No quiet timing, island budget or WPO verify pass is claimed here.

### Round 8: extraction and fresh validation in progress

Continuation stopped on concurrent same-checkout validation. The fresh
`make terrain-walk` invocation compiled successfully in 25.62 s but exited
143 during `walk_report`, before writing a fresh report. Log:
`target/terrain-round8-walk.txt`. The report still on disk contains lookup
counts (valley near 89,605; ridge near 15,049), so it is excluded from
extraction evidence. Copying that directory's valley image does not establish
restoration of the contract-only golden; that step remains pending.

Inspected the 17 retained golden before/after pairs and the preserved
scree/ridge pair: no added blur is visible. These inspections do not replace
fresh contract-only captures or functional validation. The six historical
diagnostic source checks pass. The preceding workspace log ends during
foliage without a complete result.

A separate `cargo test -p oxel-demo --test terrain
walk_shots_match_goldens -- --nocapture` process was found running in this
assigned checkout (test PID 2246760, launcher PID 2243576); it was not
started by this continuation. No process was stopped. Coordinator must
settle concurrent ownership before another serial validation run; then
finish golden restoration, full tests/build, walk, street, reserved quiet
timing and WPO verify. No new acceptance pass is claimed.

Preserved the rejected lookup and attachment extension before any sweep:
games/demo/tests/support/wp71-lookup-experiment contains the reproduction
patch against df276b46ab, historical diagnosis, quiet preflights, timing,
baseline/harness/executable hashes, cost probes, logs, before/after captures
and original terrain/stability evidence. WP-0091 can start from that patch.

Removed the lookup, storage/cache, HDR-alpha signed offset, terrain mask,
composite extension and SPEC rewrites. Retained only the contract correction
and flat/sloped rendered regression. Re-pinned only the ridge near guard
to the approved 15,748 / 10,691,078; valley stays unchanged. Rebased checked
historical diagnostic restoration without changing its replacement hashes.

Fresh format and workspace lint pass. The first workspace invocation
stopped when a concurrent sweep removed its headless executable before
execution. The serial rerun completes every workspace target, documentation
tests and locked release build successfully (release compilation 41.03s):
target/terrain-round8-workspace.txt. All ten headless integrations pass,
including exact save/load and render-isolation dumps; the island replay
matches its pinned dump. The wrapper exited 143 while its make child
continued; the complete child log, not that wrapper exit, supplies the pass.

Fresh terrain golden check passes (1 test, 111.50s). Restored terrain-valley
from the fresh contract-only walk capture, replacing the lookup reference.
Inspected before/after scree and ridge at target/terrain-before and
target/terrain-walk: no added blur, material detail retained. Inspected all
17 retained changed golden pairs against the original production reference:
terrain-beach, terrain-beach-sea, terrain-valley, terrain-valley-dusk,
terrain-cliff, terrain-overview; foliage-near, foliage-mid, foliage-impostor;
exact-water-sea, exact-water-river, exact-water-river-flow; island-0000,
island-0240, island-0420, island-0540, island-0780. These changes follow the
correct terrain normal and texel-point reconstruction used for fog, SSAO
and water-bottom planes. No additional filtering is retained. The near
shots and golden contact sheet are target/wp71-golden-inspection.png;
the actual valley restoration was inspected individually afterward.

The initial round-8 full walk was interrupted before completion. A fresh
serial full walk is running, followed by the independent street report.
Coordinator reservation for fresh alternating quiet timing against
df276b46ab on both adapters has been requested; no reservation or quiet
performance pass is assumed. WPO verification remains required afterward.

### Round 7: quiet performance gate fails (2026-11-14)

Read the full request and obtained renewed coordinator exclusivity plus
explicit permission to prepare a baseline inside the window. Exported
`df276b46ab` (0.86.0) into an isolated target directory and built it release,
locked, with eight jobs. Added the identical timing-only entry point to
both fixtures using the unchanged `times` function; current entry point is
available as `make terrain-timing`, documented in README. No renderer,
simulation, spec or golden changed this round.

All four one-second preflights pass on 32 CPUs. Alternating results:

| Run | Load 1 / 5 / 15 | CPU busy | Software GPU median / worst ms | RTX GPU median / worst ms |
|---|---|---|---|---|
| Baseline 1 | 5.578 / 3.191 / 6.263 | 0.50% | 31.51 / 51.09 | 1.36 / 3.68 |
| Final 1 | 3.026 / 2.868 / 5.974 | 0.72% | 46.32 / 65.72 | 3.34 / 5.75 |
| Baseline 2 | 2.656 / 2.795 / 5.770 | 0.50% | 31.89 / 51.75 | 1.37 / 3.75 |
| Final 2 | 1.694 / 2.508 / 5.484 | 0.37% | 46.26 / 67.09 | 3.05 / 6.68 |

Software deltas +14.81/+14.37 ms and hardware +1.98/+1.68 ms reproducibly
FAIL criterion 4. Each timing-only test passes as a measurement; no passing
performance assertion is claimed. Evidence: `target/terrain-quiet`,
including all preflights, full run/build logs and executable/harness hashes.
Baseline export/build artifacts are removed after recording evidence.
No island budget or WPO verify pass is claimed. Reported the failure to
the coordinator and requested a bounded performance optimization decision
before changing the renderer. Functional acceptance evidence from round 6
is preserved; it cannot waive this failed performance gate.

After the coordinator authorized performance-only optimization and released
the window, loaded probes gave RTX total median / world mean / composite
mean in ms: full 3.30/2.708/0.284; no lookup 1.41/1.226/0.283; no lookup
or offset 1.40/1.204/0.277. A strict same-triangle shortcut gave
3.35/2.717/0.273; frozen lookup morph gave 3.27/2.923/0.283. Software
medians were 51.94, 40.37, 38.89, 53.31, 67.43 ms respectively; loaded
outliers prevent precise software stage attribution. See docs/terrain.md
for the full breakdown and static 42-word/iteration, 16-iteration bounds.
No per-pixel iteration distribution is claimed.

The shortcut preserves full search at edges and on other triangles; forced
neighbour and failed-side regression passed in 1.41 s, but no measured
gain justified retaining it. Frozen morph changes the surface and is only
a cost bound. Both candidates are reverted, as are the knockouts. The
original production shader SHA-256 is restored to
`4c6eda15c154daa01e2c1343b306e7edbb903ff64150f50cf6d12422e7da9c0c`.
No production renderer change remains from round 7. The historical street
diagnostic keeps its exact original replacement hash; only its checked
test-file baseline was rebased for the new timing entry point.

The quiet software regression requires eliminating roughly 93% of the
added cost. None of the bounded candidates demonstrates a route to +1 ms.
Stopped under the coordinator instruction to report the cost breakdown
when no supported route remains, with status blocked and criterion 4
still failed. This is not proof that a different representation cannot
succeed. Fresh regressions and alternating quiet timings remain required
for any future optimization; island budget and WPO verify remain pending.

Final `make fmt lint` passes (Clippy 2.90 s); the six-source historical
diagnostic hash check passes; `make build` passes with the restored
production shader. The full workspace suite was not repeated in round 7:
no renderer change is retained and its saved round-6 pass remains the
functional evidence. `git diff --check` passes. Timing-only tests are
measurements, not assertions of the failed performance criterion.

### Quiet-window recovery (2026-11-14 12:50)

Read the complete recovery request and confirmed the saved final workspace
test/docs and locked release-build pass. The fresh preflight rejected the
reserved window: load 6.1235 / 4.8320 / 9.6133, CPU 99.78% busy across
32 CPUs. Evidence: `target/terrain-quiet/preflight-initial.txt`, produced by
WP-0061's `games/demo/tools/quiet_profile.py`. No timed render or build
started. Per the explicit contention stop instruction, timing stopped;
the coordinator must reserve another quiet window. Comparable unchanged
baseline/after terrain timings, the at-most-1-ms delta and island budgets
remain pending. No WPO verification or acceptance pass is claimed.

### Round 6

Implemented the approved normal-offset attachment extension and the
containing-triangle path. The selected-surface storage includes neighbours
before frustum culling, with active-quadrant masks, packed source vertices
and the identical eye-only morph. A bounded side search accepts a result
only after a barycentric containment check; singular, missing or exhausted
searches retain the original raster attributes. The signed normal offset
is stored in HDR lit alpha with terrain mask bit 2. The composite restores
all three components using axes from the half-rounded decoded normal.
An immutable geometry cache keyed by eye and selected patches avoids
re-uploading the same mesh during a pure rotation. No colour history.

The new rendered regression transports the true offset separately, reads
the actual half-float normal/lit attachments, and checks the actual composite
shader against it within 2 mm on jagged terrain. It also forces a search
starting in another patch, checks unsnapped zero offsets, and forces an
out-of-surface side search to check fallback. The latter caught coordinate
roundoff, corrected by preserving `in.rel_pos` exactly on failure.
This finite fixture is not a claim of 2 mm precision at all distances.
The focused test passes after that correction and the actual-composite
extension (1 test, 1.14 s). The original flat/sloped attachment regression
also passes (1 test, 3.62 s). Initial compile errors (pipeline wiring,
borrow ordering and WGSL reserved identifier) and a missing test material
flag were corrected before these passes. A top-projection fixture cannot
naturally cross a patch-aligned texel grid; the strengthened regression
therefore deliberately starts from the wrong selected patch and verifies
the neighbour search rather than claiming natural top-grid crossings.

First full combined-path walk passes in 240.81 s: valley 0.906/0.133%,
ridge 0.897/0.181% crawl/shimmer; near shimmer 89605/71938626 and
15049/10691078, both below the pinned pre-change bounds. Between-anchor
crawl is zero. Street is 3.125/1.244%, report only for WP-0089.
Final walk after the fallback correction and geometry cache passes in
260.04 s with all counts identical (`target/terrain-round6-final-walk.txt`).
Final loaded GPU medians are 63.18 ms llvmpipe / 0.34 ms RTX,
prepare/encode medians 0.76 / 0.47 ms. Observed loads include
19.95 / 21.35 / 20.92 and 13.75 / 20.03 / 20.65; these are not quiet
evidence and shared other rendering work.
Loaded timings (not acceptance) were llvmpipe 57.16 ms median,
1197.71 worst; RTX 0.30/0.46 ms. No quiet delta is claimed.

Inspected before/after `target/terrain-before/{scree,ridge}.png` and
`target/terrain-walk/{scree,ridge}.png`: detail remains sharp, without
additional filtering. Inspected all 17 retained changed goldens:
terrain-beach, terrain-beach-sea, terrain-valley, terrain-valley-dusk,
terrain-cliff, terrain-overview; foliage-near, foliage-mid,
foliage-impostor; exact-water-sea, exact-water-river,
exact-water-river-flow; island-0000, island-0240, island-0420,
island-0540, island-0780. They were changed in round 2 for the corrected
terrain attachment consumed by fog, SSAO and water-bottom reconstruction;
Round 6 terrain fixture reports 4 passed / 1 failed, only terrain-valley
at 289 differing pixels of 82,944. Inspected and refreshed that reference
for the containing-triangle shading and complete composite offset; other
terrain/water and forest references pass unchanged.

The historical diagnosis is retained by rebasing its exact old output
onto the SHA-256 checked current production sources, including replacement
world/composite shaders. All four old baselines were checked against their
original hashes before rebasing; diagnostic output is unchanged. It restores current source bytes in
`finally`; no historical measurement was regenerated without input changes.
SPEC 7.1/7.6/7.11 and terrain/stability evidence now describe the approved
spatial encoding and containment path. No version bump, commit or push.

Final `make fmt` and workspace lint pass (final Clippy 7.66 s).
The initial workspace test run aborted because a concurrent make sweep
removed a test executable. The first serial workspace run then passed all
demo/headless/island/terrain suites and stopped at the shared world-shader
byte-hash guard: 94 renderer units passed, 1 failed. The only world-source
edits were a terrain mask constant and contract comment. Moved the constant
into terrain.wgsl and restored world.wgsl byte-for-byte, preserving the
original guard rather than changing its expected hash. The focused complete
renderer rerun passes all 95 units, all integrations and docs.

Final uninterrupted `make test build` passes all workspace targets,
documentation tests and the locked release build. Logs:
`target/terrain-round6-final-validation.txt` (the corrected failure),
`target/terrain-round6-renderer-final.txt` (focused renderer pass), and
`target/terrain-round6-complete-validation.txt` (complete final pass).
The final workspace rerun also preserves all island dumps and reference
images. Only terrain-valley needed a new reference in this round.
The rebased historical diagnostic checks all six current production hashes
and exact replacement hashes with `python games/demo/tests/support/street_diagnosis.py --check`.
No unchanged historical render sweep was repeated.

**Remaining external gate:** coordinator-reserved quiet timing window and
its preflight, shared with WP-0061. Comparable baseline/after terrain delta
at most 1 ms and island budgets have not been established. Load observations
include 77.48 / 49.12 / 32.13 and 31.92 / 42.81 / 36.67 during final tests.
The loaded measurements cannot satisfy this gate. Status is blocked only
on that external reservation/preflight, not on implementation or a new
design approval. WPO verify is intentionally not run while criterion 4
remains incomplete; no review-ready or full acceptance claim is made.

### Round 5

Applied the split to the executable report: valley/ridge retain their
original thresholds, paths and exact near-band guards; street remains in
the full report and now runs independently with `make terrain-street`.
Its original targets continue in WP-0089. No production renderer, SPEC,
version or golden change is retained in this round.

Isolated the composite discrepancy before selecting a new encoding.
The extended diagnostic reproduces exactly 295104 crawl / 107608 shimmer
of 9472812 considered pixels, 1 passed in 141.75 s. Maximum discarded
normal displacement is 1.3546716 m, matching the maximum offset error;
estimated tangent rounding peaks at 0.0019107 m. Normal loss exceeds
1 mm on 172952 crawling pixels including 88058 shimmering pixels.
This demonstrates that the large error is a missing displacement
coordinate, rather than primarily tangent rounding or lookup failure.
The two tangent axes are perpendicular to the encoded geometric normal,
so a general containing-triangle displacement cannot be represented by
the existing attachment contract even with infinite tangent precision.

Logged a concrete approval request: carry the signed normal component in
an unused HDR alpha channel, tagged with a terrain mask bit, and extend
SPEC 7.6 step 6/composite reconstruction to rebuild the full offset. This
changes the shared attachment contract beyond the expressly authorized
7.11 stability-bullet rewrite. No colour history, target, metric or debug
distance change is proposed. Production sources were restored by the
checked diagnostic runner. Cross-patch containment, side fallback,
coherent centres and lookup timing still need implementation/validation
after that decision; this round does not claim stabilization acceptance.

Evidence: `target/terrain-round5-diagnosis.txt` and
`target/terrain-round5-encoding-test.txt`. The analytic encoding test
passes (1 test, 0.00 s, after 31.48 s release compilation), checking
coplanar and both signed nonplanar displacements. It proves why a third
coordinate is needed; it is not an acceptance test for a new encoding.
Earlier near-ground captures and goldens are unchanged, so were not
regenerated. Full workspace tests, quiet timing and WPO verify remain
pending; the known production ridge regression remains unresolved.

`make terrain-street` passes as a report (1 test, 11.17 s after 32.77 s
compilation), with unchanged production counts 3.1719% crawl / 1.2197%
shimmer, near 1.2197%, and zero between-anchor crawl. This is still a
WP-0089 target failure, not a stabilization pass. Initial format check
failed on the street-condition line wrapping; corrected it and updated
the diagnostic patch baseline so its checked restoration remains valid.
Status is blocked on the explicitly logged attachment-contract decision;
the historical street stop condition is not the reason for this block.

Production `make fmt-check lint` passes (Clippy 2.89 s). Diagnostic release
Clippy initially found two disallowed `powi` calls in the new decomposition;
replaced them with explicit multiplication. Final scoped release Clippy
passes (4.77 s); the final full correlated diagnostic passes (1 test,
120.48 s), reproducing all earlier pixel counts and both maximum error
values exactly. Logs: `target/terrain-round5-diagnostic-lint.txt` and
`target/terrain-round5-diagnosis-final.txt`. Final `git diff --check`
passes, and SHA-256 checks confirm all four temporarily patched source
files are restored to the updated checked production baselines.

### Round 4

Diagnosis-first work is complete; the evidence does not establish terrain
attribute reconstruction as the cause of the street missing its target.
The owner decision says to report and stop when attribution points elsewhere
or remains inconclusive. No cross-patch repair, side-lookup fallback change,
new stabilization or SPEC rewrite was made. Production is restored to the
round-2 attachment correction; earlier goldens remain unchanged this round.
No version bump, commit, push or reviewer was started.

Retained `make terrain-diagnosis`, the Rust fixture, exact checked patch and
Python runner under `games/demo/tests/support/`. The patch installs only
the unchanged round-3 reconstruction plus instrumentation. It checks all
four source hashes before writing, and restores original source bytes in
`finally`. This keeps prototype bindings, diagnostic APIs and shader
varyings out of production while allowing the measurements to be repeated.
Do not run it alongside builds or source edits in the same checkout.

Full-look street reproduces 295104 crawl / 107608 shimmer of 9472812
considered pixels (3.1153% / 1.1360%). All failing pixels are under-1-km
terrain at re-anchors; non-terrain has 20 considered pixels and zero
failures; far and between-anchor failure counts are zero. Diagnostic
captures assert identical geometry and integral, finite primary keys.
Full no-SSAO still fails at 2.8419% / 0.7957%; shadow pass is constant.
Albedo, mapped normal, direct and indirect pass shimmer is 0.7757%,
0.7934%, 0.7956%, 0.4563%. Different contrast mappings make these
diagnostics non-additive.

Among full-look shimmer pixels: 222 patch crossings, 220 final containment
misses, 88213 offset projection/half-quantization errors >1 mm, 75230 also
shimmer without SSAO, 44576 lack the same exact primary key anywhere in
the previous image. Among those with matching keys, the closest-centre
comparison finds only 219 changed positions >0.1 mm, 223 changed geometric
normals, 194 changed albedos, and 1896 changed resolved source triangles
(other attribute tolerance 0.00001). Exact keys include world integer
texel coordinates, projection/sign and mip; raw f32 bits are preserved
through byte-valued half channels. The complete attribute/pass table and
method caveats are in `docs/terrain.md` and `docs/stability.md`.

An initial diagnostic run failed on a counter-array bound, then the
corrected fixture passed (1 passed, 129.46 s). Initial diagnostic Clippy
found one needless range loop; fixed, then scoped release Clippy passed.
The first packaging invocation ran before patch generation completed and
failed on the missing JSON file without source mutations; the final runner
is checked separately below. The full composite-centre and local four-key
checks extend the initial report without changing reconstruction inputs.
Production validation and final runner results are recorded below.

Final packaged `make terrain-diagnosis` passes: 1 passed, 0 failed,
234.48 s, with the original full-look counts reproduced exactly. It restores
all four source files; the resulting renderer diff contains only the
previous contract fix and its fixture, and terrain.rs has no diff. The
complete ray/distance/half-offset composite reconstruction exceeds 1 mm on
88221 shimmer pixels (maximum 1.354669 m). There is no exact primary key
among the metric's four previous samples for 75447 shimmer pixels; nearest
sample keys differ for 90969. This strengthens the visibility/minification
lead, without proving a new mitigation or changing the metric. Final load
39.94 / 52.14 / 30.53 means no quiet timing evidence is available.

Final validation: `make fmt-check lint` passes; `cargo test -p oxel-render`
passes all 94 unit tests and all integration suites (2 benchmark tests
ignored), plus docs (0 tests). The final preserved diagnostic passes scoped
release Clippy through `python games/demo/tests/support/street_diagnosis.py
--lint`, and restores the production source again. `make build` passes
(release build 26.34 s), and `git diff --check` passes. Full `make test`,
the known-failing full terrain walk and WPO verify were not repeated in
this bounded diagnostic round. They remain acceptance prerequisites.

Blocked on the owner stop condition, not a missing tool or implementation
difficulty. The next owner decision must choose a bounded investigation
of primary-texel visibility/minification and composite-centre/SSAO behaviour,
or another direction supported by this evidence. No new target, view,
resolution, metric or colour-history change is requested or assumed.

No new near-ground rendering or golden inputs were retained, so no new
captures or goldens were generated. Earlier inspected before/after shots
and all previous exact near-band guards remain as listed in rounds 2/3.
Quiet timings, complete workspace tests, unchanged-dump rerun and WPO verify
are not claimed. Acceptance remains known to fail; status must not advance
to review. Recommend the next owner-directed investigation distinguish
primary-texel visibility/minification from the composite-centre encoding;
the current evidence does not justify a lookup rewrite as the street fix.

### Round 3

The owner-approved bounded containing-triangle prototype misses the street
limits. Stopped under the owner instruction to report a failing prototype
without widening the change. SPEC 7.11 is unchanged. The trial is removed
from production; the round-2 attachment correction and goldens remain.
No version bump, commit, push or reviewer was started.

Comparable 120-frame probes (crawl / shimmer %): valley 2.2985 / 0.2723,
ridge 2.2970 / 0.5410, street 3.1153 / 1.1360. Between-anchor crawl is zero
for all three. Log: `target/terrain-centre-probe.txt`. These valley/ridge
probes must not be compared directly with the combined acceptance paths.

The prototype binds the existing packed vertex buffer for fragment reads,
applies the identical eye-only morph, then resolves centre attributes on
the containing triangle. It is patch-local: out-of-patch centres still
extrapolate the boundary triangle, side-projection walks stop at eight
iterations, and no exact texel/projection/mip/source-triangle identity
regression was completed. The composite projects offsets onto the smooth
normal's plane; a centre on a different triangle may lie outside that
plane. Composite/shaded-centre equality is therefore unverified. This
failed bounded trial does not exhaust a complete implementation of the
approved design; these limitations need resolving before any future claim
about that design's viability.

Preserved local sources, inspected captures and a patch against the WP
base: `target/terrain-centre-prototype/` (`terrain.wgsl`, `terrain.rs`,
`renderer.rs`, `from-wp-base.patch`, `scree.png`, `ridge.png`). Before shots
are `target/terrain-before/scree.png` and `ridge.png`. Inspected scree and
ridge after shots retain near detail without extra blur. No new goldens
were changed for this failed experiment.

The contract fixture initially failed because an unsnapped point was
recomputed with roundoff (offset half bits 64). Preserving the original
unsnapped point fixed it, without changing the snapped probe path; the
focused fixture passes on that prototype and on the restored production
shader. Logs: `target/terrain-centre-contract.txt`,
`target/terrain-centre-contract-fixed.txt`,
`target/terrain-centre-restored-contract.txt`.

`make fmt-check lint` and `git diff --check` pass on the restored renderer.
Quiet timing remains unavailable (load observations 22.47 / 12.54 / 11.62
and 49.18 / 21.18 / 14.59). No quiet 1 ms delta, island budgets, new dump
comparison or full workspace pass is claimed. The full walk measurement
is recorded below. WPO verify is
not run because stability acceptance still fails; status is not review.

Full prototype walk: **FAIL**, street 3.115% crawl / 1.136% shimmer;
0 passed, 1 failed, 8 filtered out, 271.87 s. Combined valley is
0.908 / 0.134%, ridge 0.898 / 0.182%; both exact near guards pass:
90291 / 71938626 (0.126%) and 15254 / 10691078 (0.143%). Far shimmer
is 6553 / 110744 (5.917%) valley and 60131 / 30797452 (0.195%) ridge;
street near is 107608 / 9472812 (1.136%), with no considered far pixels.
Zero between-anchor crawl throughout. Preserved report:
`target/terrain-centre-prototype/report.txt`; run log:
`target/terrain-centre-walk.txt`.

Loaded GPU timing: llvmpipe median/worst 49.22/71.79 ms, RTX 2.21/4.39 ms.
Final load is 16.63 / 22.57 / 16.81. The RTX result is substantially
higher than the loaded round-2 observation, but neither is a comparable
quiet baseline; no timing criterion is claimed. The documentation contains
the full before/after tables. The failed bounded trial needs an owner
decision before further work under the explicit stop instruction; resolving
the listed lookup/identity/composite limitations would be the next concrete
work before any wider stabilization proposal.

### Round 2

Blocked on approval to change SPEC 7.11: resolve terrain attributes at the
primary texel centre using its containing triangle, replacing the current
pixel-triangle derivative extrapolation. Recommend this deterministic spatial
lookup without colour history. The measured residual and unsuccessful
filtering bounds below support evaluating that change; no passing outcome
is promised before measurement. Quiet timing also remains pending.

Not ready for review. The attachment-format regression is implemented and
the producer/consumer correction is retained; no spec or version change,
commit, push or reviewer was started.

* Rendered regression fails on the original shader: unsnapped W contains
  distance half bits 22845 rather than zero. It passes after the correction,
  checking oct normal and bounded/nonzero mip-zero offsets as well, on flat
  and 45-degree planes with snapping on and off (within 20 m, away from skirts).
* Comparable corrected 120-frame probes: valley 2.3491 / 0.3080%, ridge
  2.2989 / 0.5427%, street 3.1719 / 1.2197%. Zero between-anchor crawl.
  Original comparable probes and all round-1 parameter grids are preserved.
* SSAO-off street is 2.9100 / 0.8906%; unlit albedo is 2.8541 / 0.8155%;
  uniform-material full lighting is 1.2679 / 0.3005%. Removing sun shadows
  changes no counts. Weights 0..2 RGB debug is 0.8441 / 0.0932%.
* Primary texel phase debug is 0.0003 / 0.0002%; selected mip/projection
  debug is 0.0985 / 0.0010%; reconstructed normal RGB is 1.0398 / 0.2143%.
  These contrasts differ and the numbers cannot be added or subtracted.
* A direct attachment probe matched primary centre XZ half words across
  re-anchors at 30–200 m: 10820 changed oct-normal half encodings among
  19706 matching centres. The temporary readback API, injected output and
  identity test were removed after measurement. Log:
  `target/terrain-identity-probe.txt`.
* Actual triangle normal for SSAO alone gives 2.9412 / 0.9428%. With that
  normal, full wide-map mips and extra bias 0,1,2,4,8 over 4–30 m, street
  shimmer is 0.7741, 0.6849, 0.6277, 0.5417, 0.5420%. Best crawl 2.5152%.
  It saturates without passing. Diagnostic shader changes are all reverted.
* Final material isolation: no-height unlit albedo 2.8537 / 0.8153%,
  essentially unchanged from full unlit albedo; macro tint on uniform albedo
  0.3077 / 0.0672%. Repeated fully averaged wide materials over 4–30 m
  with corrected attachment, actual plane normal, full lighting and SSAO:
  2.4772 / 0.5096%, still fails. Earlier fade is diagnostic, not authorized
  production behavior. Logs: `target/terrain-no-height-albedo.txt`,
  `target/terrain-macro-only.txt`, `target/terrain-average-corrected.txt`.
* Recommended next design: resolve carried attributes in the triangle
  containing the primary texel centre, rather than extrapolating the pixel
  triangle beyond its bounds. This changes SPEC 7.11's screen-derivative
  reconstruction and needs approval. No colour history is recommended.
* Inspected before/after scree and ridge. Near material detail is preserved;
  correction removes erroneous fog/occlusion placement without mip blur.
  Before: `target/terrain-before/scree.png`, `ridge.png`. After:
  `target/terrain-contract-scree.png`, `target/terrain-contract-ridge.png`.
  Refreshed and inspected goldens: terrain-beach, terrain-beach-sea,
  terrain-valley, terrain-valley-dusk, terrain-cliff, terrain-overview;
  foliage-near, foliage-mid, foliage-impostor; exact-water-sea and
  exact-water-river and exact-water-river-flow; island-0000, island-0240, island-0420, island-0540,
  island-0780. All changes
  follow the corrected terrain attachment consumed by fog, occlusion and
  water-bottom plane reconstruction; no material filtering change is retained.
* Full evidence tables: `docs/terrain.md`, `docs/stability.md`. Local logs:
  `target/terrain-contract-probe.txt`, `target/terrain-ssao-probe.txt`,
  `target/terrain-contract-diagnostics`, `target/terrain-contract-fields`,
  `target/terrain-contract-mips`, `target/terrain-plane-probe.txt`.
* Initial lint found two new chunks_exact warnings; fixed with as_chunks,
  then lint passed; final lint and release build also pass. Initial workspace test aborted when a built executable
  disappeared during concurrent sweeping. Initial full walk exited 143
  after the valley slow turn. Full rerun completes and fails ridge near
  shimmer (15748 vs pinned 15457 / 10691078) and street (3.172 / 1.220%).
  Valley passes at 0.927 / 0.148%, near 0.139%; ridge overall passes at
  0.899 / 0.183%. Zero between-anchor crawl throughout. Pinned island
  replay dump passes. Initial serial workspace tests found changed foliage
  and terrain/water references; those were refreshed as listed above.
  All ten headless integration tests subsequently pass (357.87 s), including
  fresh-process/save-load continuity, tour goldens and simulation isolation.
  The final workspace run then fails on five changed island goldens after
  its replay test passes (278.17 s). Those five references were inspected
  and refreshed too. The remaining workspace tests and docs did not run;
  a passing complete workspace run is not claimed.
* Final `cargo test -p oxel-render` passes, including all integration tests
  and docs. Four ordinary terrain fixture tests pass; the water fixture
  subsequently passes after refreshing its third reference, river-flow.
  The complete fixture invocation before that refresh reports 4 passed,
  1 failed, 4 ignored; the focused water rerun reports 1 passed.
  `make fmt-check`, final Clippy and `git diff --check` pass. Final
  production lint and release build both pass; results are recorded in
  `target/terrain-final-validation.txt`.
  WPO verify is not run because stability acceptance is known to fail;
  status must not advance to review.
* Quiet timings remain unavailable: observed round-2 load averages include
  37.60 / 31.19 / 33.08 and 32.87 / 42.18 / 38.84. No quiet 1 ms delta or
  island budget is claimed. No live session processes were stopped.

### Round 1 (historical)

Builder round 1 stopped for a spec decision, superseded by round 2 above.

* Step 1 complete. Unchanged-renderer combined baselines: valley 0.950 /
  0.170%, ridge 0.900 / 0.183%; street (120 frames, 0.4 degrees/frame,
  standing 1.62 m at Haven centre -496, 208, pitch -4 degrees) 2.921 /
  0.900%. All no-reanchor crawl counts are zero. Historical ridge numbers
  did not reproduce, but near-band values did: exact valley 116045 /
  71938626 and ridge 15457 / 10691078 shimmer / considered pixels.
* Added the street, strict outdoor limits for all views, exact near-band
  regression guards, incremental report writes, turn captures and the short
  `make terrain-probe` experiment target. The restored renderer still fails
  the street criterion. No renderer change is retained; no goldens changed.
* Measured +2 distant bias over 1–2 km: every image metric count unchanged.
  The near-map LOD cap also caps the wide map at level 5. Tested full wide
  mip chain with biases 0, 0.5, 1, 2, 4 over both 30–150 m and 4–30 m.
  Best street probe 2.3286 / 0.4273%, still fails. Full-size shading snap
  made it worse (2.3693 / 0.5830%). Fully averaged wide material over
  4–30 m also fails (2.4496 / 0.4715%). Detailed tables and limitations
  are in docs/terrain.md and docs/stability.md. No passing after is claimed.
* Proposed next approach: cache terrain shading attributes on a world grid
  rather than reconstruct them by each triangle plane (changes SPEC 7.11),
  or retain re-anchor colour history (new state under SPEC 8.8). Request
  approval for that spec direction before implementing. Distance-based mip
  hysteresis alone cannot help fixed-eye rotation: its mip choice already
  stays unchanged while turning. Residual attribute/lighting instability
  is an inference from the averaged-material trial, not an isolated cause.
* Inspected before images: `target/terrain-before/scree.png` and `ridge.png`;
  close scree retains the original sharp grass/stone pattern. Inspected
  `target/terrain-walk/turn--496-208.png` at +4 over 30–150 m: far ground
  visibly softens yet still misses. Baseline report is
  `target/terrain-before/report.txt`; probe logs are `target/terrain-sweep`
  and `target/terrain-sweep-close`. These target artifacts are local only.
* Baseline timing: llvmpipe 35.02 ms median / 54.95 worst, RTX 4080
  0.17 / 0.37 ms. Not quiet: load observations 12.71 / 21.85 / 24.96 through
  40.04 / 23.92 / 25.79; later 68.64 / 54.76 / 37.30. The 1 ms guard and
  island budget remain unverified. No session processes were stopped.
* Successful runs: baseline `make terrain-walk` (211.01 s, before strict
  street guard), first bias walk (256.46 s), both five-point probe grids,
  full-snap probe (34.07 s), average-material probe (32.66 s), `make fmt`,
  `git diff --check`. Complete lint, workspace tests, dump comparisons and
  WPO verify were not run; acceptance is known to fail. No version bump,
  commit, push or reviewer was started.
* Final restored-renderer probe passed its no-reanchor checks (61.23 s):
  valley 2.4385 / 0.3970%, ridge 2.3046 / 0.5465%, street 2.9209 /
  0.8997%. This confirms the street baseline after restoring the shader;
  these 120-frame probes do not replace the combined valley/ridge report.
