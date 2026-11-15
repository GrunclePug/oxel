---
id: WP-0091
title: Find a constant-cost way to give each terrain texel one set of attributes
milestone: M3
lane: world
status: done
depends_on: [WP-0071]
builder: code-hard
reviewer: review
owns: [crates/oxel-render/src/**, crates/oxel-render/tests/**, crates/oxel-terrain/src/**, crates/oxel-tool/src/**, games/demo/**, SPEC.md, docs/**]
delegate: none
mode: single
skills: []
---

## Goal
Find out, with measurements, whether terrain texels can each get one set of shading attributes (position, normal, weights, macro variation) whichever pixel or triangle draws them, at a cost within +1 ms per frame on both adapters. If so, build it; if not, say what would.

## Context
- Follows WP-0071 (distant terrain shimmer), which landed only the terrain G-buffer contract correction. Read its Context decisions, Handoff, `docs/terrain.md`'s cost breakdown and its preserved experimental lookup (source, logs, quiet timings) first.
- **What WP-0071 proved:** resolving the attributes on the terrain triangle containing each primary texel centre, instead of extrapolating along the pixel's own triangle (SPEC 7.11), holds the valley and ridge turns within SPEC 8.6's targets with their near-ground guards. But its per-pixel triangle search cost +1.9 ms on RTX (world pass 2.71 against 1.23 ms) and +14.6 ms on lavapipe in quiet paired timing, and two bounded optimizations (a same-raster-triangle shortcut, a frozen lookup morph) gained nothing. It also needed the composite to receive terrain's displacement along the normal (an HDR-alpha offset with a terrain mask), which the 2D texel-centre offset drops.
- **Constant-cost candidates to evaluate first, cheapest first:** a baked per-texel attribute field (the terrain's texel attributes written into a texture per patch and level as patches build, off the render thread like WP-0040's patches, so a pixel does one fetch); evaluating the heightfield analytically at the texel centre (terrain is a regular grid, so its containing triangle is computable from the texel's position without a search); or carrying per-triangle data that makes the containing triangle the pixel's own. Measure each one's cost before building it out.
- **Must hold:** eye-only morphing (SPEC 7.11: a function of eye position, never of direction), patch and level-boundary consistency, a containment fallback, exact texel identity, coherent composite centres, unchanged dumps, at most +1 ms on both adapters in quiet paired timing, and room for WP-0061's island budget.
- The street turn's own target is WP-0089's; report the street with each candidate but don't chase it here.
- SPEC 7.1, 7.6 and 7.11 change only for the implementation that passes; decide the wording with Sol at that point.

**Coordinator decisions (2026-11-15).**
- **11:25, with Sol.** WP-0089 builds on this WP's result. The two WPs share one +1 ms budget per adapter, measured against the baseline from before either WP. If no viable constant-cost representation is found, report it and stop, with no further sweeps or contract expansion.
- **12:05, answering R1-F1.** The stop rule permits screening out a candidate on a structural failure instead of timing it. But the failure has to be measured on the engine's real terrain, not on a synthetic fixture:
  - **Construction-time bake:** screening it out is accepted. Its staleness (0.3125 m) and its dense cost (1 GiB, 262–304 ms of CPU) were measured through `build_patch` and `morph_range`.
  - **Own-triangle payload:** measure its accuracy on the demo's real generated terrain, through the engine's terrain code, at the texel sizes the valley, ridge and street walks actually draw. Report the error between the payload's value and the canonical containing-triangle value at those texel centres: the maximum, a high percentile, and the share of texels over a stated tolerance. If that measured error disqualifies it, no GPU timing is needed; say so. If it doesn't, build a bounded texel-aligned variant and screen its cost. Either way, one bounded measurement, not a sweep.
  - **Also fold in the review's small findings:**
    - R1-F2: call the arithmetic tests illustrative, or drive them through `build_patch`.
    - R1-F3: correct the record-layout description.
    - R1-F4: move the paragraph next to the cost breakdown, and give the stopping reason without naming process roles.
    - R1-F5: use checked conversions, or `#[expect]` with a reason.

## Deliverables
- A cost and accuracy comparison of the candidates; the winning representation built and validated, or a report naming what would be needed.

## Steps
- [x] Reproduce WP-0071's valley/ridge results and costs from its preserved evidence.
- [x] Prototype and measure each candidate's cost and accuracy (loaded timings as relative evidence only). Structural failures screen out the construction-time bake and own-triangle payload before GPU integration; analytical hybrids are render-screened.
- [x] Build the best one fully; quiet paired timing in a coordinator-reserved window. Not taken under the negative-result alternative: no viable candidate demonstrated; no quiet performance pass claimed.

## Acceptance criteria
1. Valley and ridge meet at most 1.6% crawl and 0.25% shimmer, zero crawl between re-anchors, and their pinned near-ground ratios (valley 116,045 / 71,938,626, ridge 15,748 / 10,691,078) or better; the street turn is reported.
2. Frame time on the terrain walk rises by at most 1 ms on both lavapipe and the GPU, in quiet alternating timing against the tree before this WP.
3. Near-ground shots before and after are in the Handoff and were inspected; every changed golden is named; dumps unchanged. `make lint` and `make test` pass.
4. Or, if no candidate meets 1 and 2: the Handoff gives each candidate's measured cost and accuracy and names the change that would meet them.

## Verify
```
make lint
make test
```

## Out of scope
- Colour history or temporal filtering (SPEC 8.8); the street turn's own target (WP-0089).

## Progress log
- 2026-11-15 11:18 [runner] round 1 started for builder code-hard
- 2026-11-15 11:19 [builder gpt-sol-high] Read WP-0071 preserved accuracy and quiet timings: lookup cost fails both adapters; starting constant-cost representation probes. A coordinator-reserved quiet window will be needed after candidates are prepared.
- 2026-11-15 11:21 [builder gpt-sol-high] Prepared analytical grid probe from preserved lookup with complete normal-offset attachment; moving eye-only vertex morph and attribute decoding out of per-fragment work. Baseline and candidate loaded timing will screen the shared budget before accuracy runs.
- 2026-11-15 11:26 [builder gpt-sol-high] Street with eye-prepared canonical float attributes remains 3.1248/1.2435 percent with zero between-anchor crawl. Packed analytical grid screen is 50.22 ms software and 3.09 ms RTX; float screen was 45.75/3.11 ms. These loaded probes do not show budget headroom. Preparing exact unchanged baseline and structural bake/payload checks.
- 2026-11-15 11:31 [builder gpt-sol-high] Structural checks pass: construction-time bake has 0.3125 m stale height; own raster triangle extrapolates a coarse texel centre by 2 m; a folded side projection has two contained intersections. Dense 64-byte bake uses 1 GiB and 262-304 ms per finest patch. Renderer probes archived and production restored; float valley 0.906/0.133 percent with near 89605/71938626. Preparing negative-result evidence and final verification.
- 2026-11-15 11:32 [builder gpt-sol-high] Bounded screens complete with no viable complete constant-cost representation demonstrated; production renderer restored, two source patches and four inspected shots preserved. Functional float valley/ridge guards pass and street still fails. Full-walk command exited 143 after functional report during timing tail; no quiet or island-budget pass claimed. Report-only handoff ready; running WPO verification.
- 2026-11-15 11:33 [builder gpt-sol-high] First verify stopped at profiling Instant lint; added the required expect with a profiling-only reason. Renderer patches checked for applicability and irrelevant packed-patch blank-line hunk removed. Re-running verification.
- 2026-11-15 11:34 [builder gpt-sol-high] WPO verify passed and set review; its output listed lint and formatting only. Running the explicitly required make test and final restored-renderer release build before handback.
- 2026-11-15 11:55 [builder gpt-sol-high] make test passed: all workspace targets and doc tests, including headless replay/goldens and crawl regressions. Strengthened same-facing side-intersection fixture also passes its targeted check. Building restored production release binaries next.
- 2026-11-15 11:56 [builder gpt-sol-high] Restored release build passed in 42.62s. Full workspace tests and docs pass, as does the strengthened same-facing side fixture. Final report and Handoff record all checks and the earlier diagnostic exit 143. Running the final WPO gate.
- 2026-11-15 11:56 [builder gpt-sol-high] Final WPO verification passed: lint, format, scoped Clippy and ownership. Full make test and restored make build passed separately. Report-only result is ready for review; no viable complete constant-cost representation, no quiet-budget claim, and no production renderer replacement.
- 2026-11-15 11:57 [runner] builder session ran on gpt-sol-high
- 2026-11-15 11:57 [runner] verification skipped: the builder's wpo verify passed on this tree (only the WP file changed since)
- 2026-11-15 11:57 [runner] independent review: routes of gpt models are left out (the builder's)
- 2026-11-15 12:02 [runner] reviewer session ran on claude-opus-high after fallbacks (agy-opus-5.5-high: session_error ())
- 2026-11-15 12:02 [runner] review 1 requested changes: R1-F1
- 2026-11-15 12:02 [runner] round 2 started for builder code-hard
- 2026-11-15 12:04 [builder gpt-sol-high] Read coordinator 12:05 decision. Preparing one real-island own-triangle accuracy screen through selected build_patch meshes with walk mip selection; correcting R1-F2 through R1-F5 alongside it.
- 2026-11-15 12:07 [builder gpt-sol-high] Real-island payload screen passed: valley max 0.964905 m, ridge 0.184986 m, street 0.327523 m; p99 and unique-texel failure shares recorded with limits. Corrected illustrative fixtures, bake layout, docs placement and cast expectations for R1-F2 through R1-F5. Running WPO gate next.
- 2026-11-15 12:08 [builder gpt-sol-high] First round-2 verify found banned std hypot/log2 in diagnostic code; replaced both with oxel_core::libm. Re-running accuracy to confirm recorded results before final verification.
- 2026-11-15 12:09 [builder gpt-sol-high] Accuracy screen now uses street headings -10,14,37.6 within its actual 120-frame turn. Final street max 0.076389313 m, p99 0.013713837 m, 1009/27145 texels over 1 mm (3.7171%); valley/ridge unchanged. Targeted release test passes. Prior gate passed lint/format/scoped Clippy; repeating after this correction.
- 2026-11-15 12:09 [builder gpt-sol-high] Final round-2 WPO verify passed make lint, format and scoped Clippy; all findings answered and status review. Real-island accuracy release test passed. R1-F1 and small findings addressed; production renderer, goldens, dumps, SPEC and version unchanged.
- 2026-11-15 12:09 [runner] builder session ran on gpt-sol-high
- 2026-11-15 12:09 [runner] verification skipped: the builder's wpo verify passed on this tree (only the WP file changed since)
- 2026-11-15 12:09 [runner] independent review: routes of gpt models are left out (the builder's)
- 2026-11-15 12:15 [runner] reviewer session ran on claude-opus-high after fallbacks (agy-opus-5.5-high: session_error ())
- 2026-11-15 12:15 [runner] verified and review passed; done

## Review
### Review 1, round 1 (claude-opus-high for review, 2026-11-15 12:02)
I found one blocking problem. Both Try it commands work and most of the report holds up, but one of the three candidates has no measured cost and no measured accuracy, which criterion 4 requires.

What I ran and checked:
- **First Try it command** (structure tests plus the dense-bake screen): 3 passed, and it printed 0.312500 m, 2.000000 m and the two side intersections. Bake construction took 1.898, 16.362 and 422.038 ms at levels 4, 2 and 0; the level-0 time depends on machine load.
- **Second Try it command** (production shots): passed in 7.82 s. The fresh `scree.png` and `ridge.png` are byte-identical to the archived `scree-before.png` and `ridge-before.png`. I compared the scree before and candidate shots myself: the material stays sharp and there is no blur.
- **Archived patches:** both SHA-256 hashes match the report. `git apply --check` succeeds for each against this tree (offsets of 2–3 lines). Both local probe binary hashes also match.
- **Report numbers:** every historical figure matches `games/demo/tests/support/REPORT.md` and `docs/terrain.md`: 0.927/0.148, 100246, 15748, 31.51→46.32, 31.89→46.26, 1.36→3.34, 1.36→3.05, world 2.708/1.226. The float candidate's own figures (valley 0.906/0.133 with near ground 89605, ridge 0.897/0.181 with 15049) are within criterion 1.
- **Production unchanged:** the diff touches only a test-only `mod attribute_probe;` in `terrain.rs`. No renderer, shader, golden or simulation file changed.
- **Probe triangles:** the probe and patches split each grid square on the same diagonal as the mesh (`terrain.rs:587–589`), so their barycentric formulas are correct.
- **Nothing found:** in determinism (the `Instant` use carries an `expect` with a reason), the README, Cargo.lock or the version number.

FINDING R1-F1 BLOCKING crates/oxel-render/src/terrain/attribute_probe.rs:101
  Basis: AC4, "Or, if no candidate meets 1 and 2: the Handoff gives each candidate's measured cost and accuracy and names the change that would meet them."
  Problem: The Handoff gives the own-raster-triangle payload no measured cost ("No GPU timing for this incorrect payload", "not built or timed"). Its accuracy figure is not measured either. The test calls no engine code: it computes `2.0*2.0 - 2.0 == 2.0` on a made-up h=x*z, yet the Handoff calls it "a real four-metre texel centre". The variant it does test, a plane with no check, is production's SPEC 7.11 extrapolation, whose cost and accuracy are already the baseline. The WP's actual candidate, "per-triangle data that makes the containing triangle the pixel's own", appears only as a mip-0 worst-case count (33,554,432 triangles). Patches never draw at mip 0 except right next to the eye, so that count is not the cost of the texel sizes the walk actually shows.
  Fix: Either measure the cost and accuracy of a bounded texel-aligned variant at the texel sizes the walk actually draws, or state the payload's cost and accuracy from measured data and stop calling the synthetic 2 m fixture "real".

FINDING R1-F2 NON-BLOCKING crates/oxel-render/src/terrain/attribute_probe.rs:116
  Basis: Report accuracy. The docs and Handoff cite "three structural tests passed" as evidence.
  Problem: Two of the three tests only assert constant arithmetic (`0+0.5*(2-0)==1`, `canonical - extrapolated == 2.0`) and would pass whatever the engine does. Only `a_patch_build_bake_is_stale_when_the_eye_moves` exercises `build_patch` and `morph_range`.
  Fix: Describe them as illustrative fixtures, or drive them through `build_patch` with a real field.

FINDING R1-F3 NON-BLOCKING docs/terrain-attributes.md:68
  Basis: A doc claim does not match the code.
  Problem: The doc says each record holds "position, two-component normal, macro, ten weights", with vertices "already morphed". In `points()` (attribute_probe.rs:51–60), `p[3]=1.0`, `p[4]` is the macro value, `p[5]` stays 0, and there is no normal at all. Only height is morphed; normals and weights use the base values, not their targets. The 64-byte size is unaffected.
  Fix: Correct the layout description, or store the morphed normal and weights the doc describes.

FINDING R1-F4 NON-BLOCKING docs/terrain.md:58
  Basis: Readability of the project docs.
  Problem: The WP-0091 paragraph sits at the top of `## Use`, ahead of the API example, though it is cost and stability history. `docs/terrain-attributes.md:761` also ends with "the coordinator's bounded-investigation decision", which refers to the orchestration process in a product doc.
  Fix: Move the paragraph next to the cost breakdown, and give the stopping reason without referring to process roles.

FINDING R1-F5 NON-BLOCKING crates/oxel-render/src/terrain/attribute_probe.rs:66
  Basis: ~/code/rust/CLAUDE.md: "Avoid `as` casts that can truncate or wrap: use `From`, `TryFrom`, or a checked method."
  Problem: The test code uses `x.floor() as usize`, `as f32` and `as f64`. The values are bounded today, so nothing is wrong now.
  Fix: Use checked conversions, or add `#[expect]` with a reason.

ORCHESTRATOR: The Handoff cites "the coordinator decision, stop without further sweeps", but no such decision is in the WP file or the WP-0091 events I found. If the coordinator did approve a structural screen-out of the bake and payload candidates instead of measuring them, record that in the WP's criteria or Context. That would settle R1-F1.

VERDICT: CHANGES_REQUESTED
### Review 2, round 2 (claude-opus-high for review, 2026-11-15 12:15)
I re-ran both Try it commands and checked the new real-island screen against the engine. R1-F1 is resolved and I found no new blocking problem.

**First Try it command:** 4 tests passed.
- The bake staleness and illustrative fixtures printed 0.312500 m, 2.000000 m and the two side intersections.
- The bake took 1.913, 17.419 and 317.214 ms at levels 4, 2 and 0. These times depend on machine load.
- `real_island_payload_accuracy` reproduced every figure the Handoff and `docs/terrain-attributes.md` give:
  - valley 29957 samples, levels 1–9, max 0.964904785 m, p99 0.032991398 m, 1293 over 1 mm (4.3162%);
  - ridge 42103 samples, levels 2–9, max 0.184985654 m, 44 over 1 mm (0.1045%);
  - street 27145 samples, levels 2–9, max 0.076389313 m, p99 0.013713837 m, 1009 over 1 mm (3.7171%);
  - zero crossings excluded on all three.

**Second Try it command:** passed in 7.42 s. Fresh `scree.png` and `ridge.png` are byte-identical (same SHA-256) to the archived `*-before.png`.

**The screen uses the engine's real inputs:**
- **Mip formula:** it matches `terrain_lod` in `terrain.wgsl:126-144`: `MIP_BIAS` 0.25 plus 0.5 gives the 0.75 offset, focal distance is `sun_params.y`, 128 texels/m, capped at level 9.
- **Morph:** horizontal distance and `morph_range` match `terrain_morph` and `terrain.rs:194`.
- **Mesh split:** the raster and containing triangles use the mesh's a–c diagonal (`terrain.rs:585-586`).
- **Camera pose:** it matches the crawl turns.
  - Eye height: `ground()` + 1.62 m (`walk.rs:35,84`).
  - Pitch is -4°, and yaw runs -10→109.6° (300 frames × 0.4) for valley and ridge, -10→37.6° (120 frames) for the street (`terrain.rs:430,563-564`).
  - Rotation is yaw then pitch (`snapshot.rs:39`), with a 60° vertical field of view at 384x216 and a 6000 m view.
- **Plane extrapolation:** the formula and the containing-triangle barycentrics are correct.

**Nothing found in:** production code (the only change is the test-only `mod attribute_probe;`), goldens, dumps, SPEC, version, README, Cargo.lock and determinism (the profiling `Instant` carries an `expect`, and the probe uses `oxel_core::libm`). The R1-F2 to R1-F5 fixes are in place: fixtures labelled illustrative, record layout corrected, paragraph moved beside the cost breakdown, casts covered by `#[expect]` with a reason.

RULING R1-F1 RESOLVED: The coordinator's 12:05 decision accepts a structural screen-out measured on real terrain. The payload's accuracy is now measured on the generated `small.ron` island through `select`, `build_patch` and `morph_range`, at the levels the valley, ridge and street walks draw. The Handoff reports max, p99 and the share over a stated 1 mm tolerance, and says why no GPU timing is needed. I reproduced every number. The 2 m fixture is now called synthetic, the 33,554,432-triangle count is called a worst-case illustration, and the texel-aligned variant is reported as unbuilt and untimed.

FINDING R2-F1 NON-BLOCKING crates/oxel-render/src/terrain/attribute_probe.rs:244
  Basis: Report accuracy. The near-ground sample is narrower than "the texel sizes the walks actually draw" suggests.
  Problem: Any triangle with a vertex less than 0.05 m in front of the camera (`camera.iter().any(|v| v.z >= -0.05)`) is skipped whole, not clipped. Near the feet at -4° pitch, this drops some of the finest-level texels (no level 0 appears). The result still disqualifies the payload, so the conclusion stands.
  Fix: Note the near-plane exclusion beside the other exclusions in `docs/terrain-attributes.md`.

FINDING R2-F2 NON-BLOCKING docs/plan/wp/WP-0091-constant-cost-terrain-texel-attributes.md:226
  Basis: Report accuracy.
  Problem: The Handoff says the missing `sea_level` compile failure twice ("The first structural compile failed…" and "The initial compile lacked…"). The builder's R1-F1 ledger answer still cites the superseded street maximum of 0.327523 m; the final measured value is 0.076389313 m.
  Fix: Drop the duplicate sentence. Treat the Handoff's street figure as authoritative.

FINDING R2-F3 NON-BLOCKING docs/terrain-attributes.md:182
  Basis: R1-F4's direction ("give the stopping reason without referring to process roles"), applied to the rest of the product doc.
  Problem: The Reproduction section still names "WPO's lint/format/ownership verification", which is orchestration tooling, in a product doc.
  Fix: Say "`make lint` and formatting checks passed".

FINDING R2-F4 NON-BLOCKING crates/oxel-render/src/terrain/attribute_probe.rs:3
  Basis: ~/code/rust/CLAUDE.md: "Fix what clippy reports instead of suppressing it."
  Problem: The module turns on three pedantic cast lints with `#![warn]` only so the `#![expect]` below is met. In effect this is a blanket suppression of lints that are off by default. It's harmless in test-only code.
  Fix: Drop both attributes, since the lints are off by default, or use checked conversions at the few cast sites.

VERDICT: PASS

## Try it

```sh
cargo test --release --locked -p oxel-render --lib attribute_probe -- --include-ignored --nocapture
cargo test --release --locked -p oxel-demo --test terrain attribute_screen_shots -- --ignored --nocapture
```

The first command prints the stale bake error (0.312500 m), own-triangle
illustrative error (2 m), illustrative side intersections, real-island
own-triangle max/p99/error shares and dense-bake memory/CPU measurements.
It allocates up to 1 GiB; CPU timings vary with load.
The second captures current production scree/ridge shots to
`target/terrain-attribute-shots`. Read `docs/terrain-attributes.md` for
the experimental renderer patches and their reproduction constraints.
No production rendering behaviour changes in this report-only result.

## Handoff

Negative-result investigation; no viable complete constant-cost
representation demonstrated. See `docs/terrain-attributes.md` for the
bounded candidates, exact limitations, baseline, measurements and source
archives. This does not prove that every possible constant-cost design
fails. In particular, a sparse dynamically evaluated field is untested.

Measured screens:

* Construction-time per-texel bake: actual patch fixture has 0.312500 m
  stale height after moving the eye. Dense 64-byte top-field CPU builds
  take 1.803/17.138/261.646 ms at map levels 4/2/0 (second run
  1.793/22.029/304.358 ms); finest patch is 1 GiB. No GPU accuracy or
  frame-time claim for this structurally invalid static bake.
* Analytical, eye-prepared vertex field: float loaded total medians
  45.75 ms software / 3.11 ms RTX, world means 43.963/2.599 ms.
  Tighter packed field with direct top barycentrics: 50.22/3.09 ms,
  world 47.265/2.500 ms. Fresh unchanged loaded baseline: 44.60/1.65 ms,
  world 47.145/1.219 ms. Software is contended; these are not quiet
  paired deltas. No shared +1 ms headroom demonstrated. Hybrids retain
  bounded side walking and patch scans; they are not complete
  constant-cost solutions. Float timing predates its separate direct-top
  branch, while float accuracy/captures and packed timing include it.
* Own raster triangle payload: engine-selected, eye-morphed `build_patch`
  meshes of the actual small.ron island, CPU rasterized at three headings
  within the walks, show max/p99 height errors of 0.964904785/0.032991398 m
  valley, 0.184985654/<0.000000001 m ridge, and 0.076389313/0.013713837 m
  street. Unique texels over 1 mm: 1293/29957 (4.3162%), 44/42103
  (0.1045%), 1009/27145 (3.7171%). Drawn map levels are 1–9 valley,
  2–9 ridge/street (up to 4 m texels). This top-projection geometric
  screen has zero excluded patch crossings; it excludes side projections,
  skirts, water and non-terrain occluders and is not a crawl measurement.
  See the report for exact sampling, weighting and CPU precision limits.
  The 2 m example is synthetic arithmetic, not real-terrain evidence.
  Per the 12:05 decision, measured real-terrain position error screens
  out the unchecked payload without GPU timing. Texel-aligned geometry
  remains unbuilt/untimed; its 33554432 finest-patch triangles were only
  a worst-case illustration, not the walk cost.

Float canonical attributes alone reproduce valley 0.906/0.133% and ridge
0.897/0.181% crawl/shimmer, near shimmer 89605/71938626 and
15049/10691078. Street is 3.1248/1.2435%, near 117795/9472812;
zero between-anchor crawl throughout. The full-walk functional report
completed, then its trailing timing terminated with exit 143; the whole
command is not claimed to pass. Independent street and timing tests pass.
The first structural compile failed for a missing `sea_level` method;
fixed, then the bake fixture, illustrative arithmetic and construction
screen passed twice. Round 2 real-island accuracy screen passed (1 test);
the final street sample uses its actual -10..37.6 degree turn range.
The initial compile lacked the required sea_level method; added it.
Round-2 verification first rejected std hypot/log2; switched to libm,
then lint/format/scoped Clippy passed. The final gate is repeated below
after the shorter street range correction. Existing full workspace tests,
release build and image evidence remain applicable: production inputs
and code are unchanged, and the new accuracy fixture is ignored by default.

Inspected fresh before/candidate shots are linked in the report and
preserved as `games/demo/tests/support/wp91-attributes/{scree,ridge}-{before,candidate}.png`.
Material detail remains sharp. Every changed golden: none. Production
renderer/composite sources are restored byte for byte; no simulation or
asset inputs change and dumps retain their existing reference tests.
No SPEC or version change, commit, push, or review delegation performed.

Next design would need sparse canonical texel keys, a surface branch for
folded side projections, bounded neighbour/level addressing, exact
vertex-specific eye morphs, and amortized resolution with coherent
composite centres. Its cost is unknown, not a promised +1 ms solution.
Per the coordinator decision, stop without further sweeps. WP-0089 has
no canonical renderer delivered by this report and must not duplicate
the archived lookup. Both changes still share +1 ms against the pinned
pre-WP baseline; no budget share is approved by these loaded screens.

Final checks: `make test` passed all workspace targets and doc tests;
the strengthened same-facing side-projection fixture also passed its
targeted test. `make build CARGO_BUILD_JOBS=8` passed (restored release
binaries). WPO lint/format/ownership verification passed before these
final records and is re-run below. All retained production changes are
test-only wiring/fixtures and the report; no golden changed.
