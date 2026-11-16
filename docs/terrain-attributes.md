# Terrain attribute representation screens

WP-0091, 2026-11-15. Production baseline is
`21aa1d02b5b4f51abd1733c1b81bbad21db71085` (the tree before either
WP-0091 or WP-0089). No candidate is retained in production and no SPEC
wording or golden image changes. These are bounded feasibility screens,
not a demonstration that every constant-cost representation is impossible.

## Baseline and historical comparison

The preserved WP-0071 [report](../games/demo/tests/support/REPORT.md)
pins production valley/ridge crawl and shimmer at 0.927/0.148% and
0.899/0.183%, with near shimmer 100246/71938626 and 15748/10691078.
Between-anchor crawl is zero. Its contained-triangle experiment measured
0.906/0.133% and 0.897/0.181%, near 89605/71938626 and
15049/10691078, with coherent three-component composite offsets.

Historical quiet pairs for that lookup were 31.51 -> 46.32 ms and
31.89 -> 46.26 ms on lavapipe; 1.36 -> 3.34 ms and 1.37 -> 3.05 ms
on RTX 4080. These historical comparisons predate the contract correction;
they are not WP-0091 acceptance pairs. Historical RTX world means were
2.708 ms with lookup and 1.226 ms without it. Freezing the morph and
the same-raster-triangle shortcut did not save useful time.

## Candidates

| Representation | Measured screen | Accuracy and limitation |
|---|---|---|
| Per-texel field baked when a patch builds | CPU construction below; no GPU trial | The actual patch fixture changes height by 0.312500 m when the eye moves, while the baked field remains fixed. It must be rebuilt or retain vertex-specific morph information. |
| Analytically addressed, eye-prepared vertex field, floats | Loaded software 45.75 ms, RTX 3.11 ms total medians | Removes per-fragment morph/decode; contains side hits and keeps full normal offset. Canonical street remains 3.1248/1.2435% crawl/shimmer, zero between-anchor crawl. |
| Same field, packed to eight words per vertex | Loaded software 50.22 ms, RTX 3.09 ms total medians | Further quantizes normals and weights after morphing. No full accuracy validation: it demonstrated no useful timing gain over floats. |
| Own raster triangle's attribute payload | Real-island geometric accuracy screen below; no GPU timing needed if containment fails | An unchecked plane does not contain the texel centre. Retaining neighbour resolution ceases to be the own-triangle candidate. |

The analytical probes still use the preserved bounded side-intersection
walk and selected-patch scan on crossings. They are hybrids, not completed
constant-cost implementations. Top projection addresses a regular grid
cell and its diagonal directly; side projection discards a horizontal
coordinate, and a ridge can have two contained intersections at the same
projected coordinate (the fixture gives x=0.5 and x=2.5 at height 1,
both on rising slopes, so projection sign does not disambiguate them).
Regular XZ addressing alone cannot identify that branch.

Both probes retain the entire selected surface before frustum culling,
active quadrant containment, raster fallback on failed containment, and
the signed normal offset in HDR alpha consumed under a terrain mask.
The float probe uses 20 words per vertex; the packed one uses eight.
Both prepare attributes on the render thread when the eye/selection
changes, so neither demonstrates the requested off-thread field lifecycle.
Stationary-shot timing does not measure that moving-eye preparation cost.

Timing used the existing nine-shot `timing_report` harness, 20 frames per
shot after building patches, software view 6000 m and hardware 12000 m,
384x216. Builds and other diagnostics overlapped some loaded measurements.
No quiet reservation, preflight, paired acceptance delta, or island-budget
claim is made. The first float timing run preceded the separate straight-line
top branch used in the subsequent street/full-walk binary; do not attribute
that timing to the latter branch. Packed timing includes that branch.

## Dense bake construction screen

`terrain::attribute_probe::baked_field_cost_screen` constructs one 32 m
patch's top-projected field using direct containing-triangle barycentrics.
It stores 16 floats per texel: XYZ position, a constant 1, base macro
variation, a zero slot and ten base weights. Height alone is morphed;
the record contains no normal and does not morph macro or weights.
Timings exclude generation, height morph preparation, upload, other
projections and mip levels. The fixture has constant normals/weights;
this is a storage/construction screen, not a complete attribute baker.

| Map level | Texels | Bytes | CPU construction ms, first run |
|---|---:|---:|---:|
| 4 | 65536 | 4194304 | 1.803 |
| 2 | 1048576 | 67108864 | 17.138 |
| 0 | 16777216 | 1073741824 | 261.646 |

One logical record lookup here would require four RGBA32 texture loads
or a 64-byte storage record, not one RGBA texture fetch. Half precision,
packing, and storing only requested texels could reduce memory. They do
not make a construction-time bake follow vertex-specific eye morphs.
These numbers do not rule out a sparse dynamically evaluated field.

The illustrative triangle-payload arithmetic uses h=x*z on a metre grid: the raster point
(0.75,0.25) and a four-metre texel's centre (2,2) identify the same texel.
The raster triangle's plane gives h=2 at the centre; the containing grid
vertex gives h=4. Texel-aligned geometry could remove that mismatch, but
a finest 32 m patch covers 4096 squared texels (up to 33554432 triangles
if every square is split), rather than the existing 2048 surface triangles.
This is a worst-case allocation illustration, not a measured cost of the
walk's drawn mip levels. That variant was not built or timed. The arithmetic
and folded-side examples illustrate geometry; they do not test engine code.
The bake staleness fixture and the real-island screen do exercise engine code.

## Own-triangle accuracy on the generated island

`terrain::attribute_probe::real_island_payload_accuracy` generates the same
`small.ron` island and uses engine `select`, `build_patch` and `morph_range`.
Valley (-48,-176), ridge (-752,-720) and Haven use the walk's standing eye
(ground + 1.62 m), -4 degree pitch, 60 degree field of view and 6000 m range.
One bounded sample covers yaw -10, 50 and 109.6 degrees for valley/ridge,
and -10, 14 and 37.6 degrees for the shorter street turn, all within their
medium-turn ranges. A CPU perspective rasterizer resolves the nearest terrain
triangle at 384x216 pixel centres. Its smooth, eye-morphed packed normals
choose the dominant projection and whole mip using `terrain_lod`'s formula
(128 texels/m, quarter-level bias, maximum level 9).

For top-dominant samples it snaps XZ to that mip's primary texel centre,
compares the raster triangle's plane height there with barycentric height
on the containing triangle of the selected, morphed engine patch, and keeps
the maximum observed error for each unique (patch, mip, texel) key across
all three headings. Each key has equal weight. The tolerance is 1 mm;
height error alone disqualifies a representation requiring one position
per texel, without needing a normal/weight error or GPU timing trial.

| Walk | Texels | Drawn map levels (widths) | Maximum height error m | p99 m | Texels over 1 mm |
|---|---:|---|---:|---:|---:|
| Valley | 29957 | 1–9 (0.015625–4 m) | 0.964904785 | 0.032991398 | 1293 / 29957 (4.3162%) |
| Ridge | 42103 | 2–9 (0.03125–4 m) | 0.184985654 | <0.000000001 | 44 / 42103 (0.1045%) |
| Haven street | 27145 | 2–9 (0.03125–4 m) | 0.076389313 | 0.013713837 | 1009 / 27145 (3.7171%) |

All three have zero excluded patch/quadrant crossings. The sample excludes
side-dominant projections, skirts, water and non-terrain occluders, and
skips (does not clip) triangles within 0.05 m in front of the camera, so the
finest-level texels right at the feet are not sampled; it is a
geometry accuracy screen, not a replacement for the full crawl/shimmer
metric. CPU f64 rasterization and interpolation do not reproduce GPU
subpixel coverage or f32 rounding exactly. Errors of 0.076–0.965 m are
well above those precision differences and the stated tolerance. The
ridge p99 is below 1 nm because fewer than 1% of its sampled texels fail;
its maximum and failure share still expose the mismatch.

This rules out the unchecked own-raster-triangle payload at actual walk
mips, rather than just at a hypothetical finest allocation. Under the
accepted structural-failure screen, no GPU timing is needed. It does not
measure or rule out a texel-aligned geometry variant: that would need to
split geometry and handle level boundaries and side branches consistently.

Reproduce only this measurement with:

```sh
cargo test --release --locked -p oxel-render --lib real_island_payload_accuracy -- --ignored --nocapture
```

## What remains

The float binary's full-walk partial report completed all functional
paths: valley 0.906/0.133%, near shimmer 89605/71938626; ridge
0.897/0.181%, near 15049/10691078; street 3.125/1.244%, near
117795/9472812. Every between-anchor crawl count was zero. These match
the preserved contained-triangle accuracy. The command subsequently
terminated with exit 143 during its trailing timing work; it is not
reported as a passing full `walk_report` test. Independent street and
timing tests passed. No cause for that termination was established.

Fresh baseline and candidate shots were inspected side by side:
[scree before](../games/demo/tests/support/wp91-attributes/scree-before.png),
[scree candidate](../games/demo/tests/support/wp91-attributes/scree-candidate.png),
[ridge before](../games/demo/tests/support/wp91-attributes/ridge-before.png),
[ridge candidate](../games/demo/tests/support/wp91-attributes/ridge-candidate.png).
The grass/scree detail remains sharp; small surface shading differences
are visible, without a general blur. No golden changed. Production
renderer and composite source are restored byte for byte; only test
modules and an ignored screenshot fixture remain alongside this report.

No tested representation demonstrates the shared +1 ms allowance, and
no canonical-attribute renderer is supplied for WP-0089. The coverage
prototype must not assume this investigation delivered its base.
The street still requires work even on the float canonical probe.

A further candidate would need a sparse, surface-branch-aware texel field:
canonical keys independent of the raster triangle, bounded neighbour and
level addressing, exact vertex-morphed evaluation refreshed on eye changes,
and a coherent composite centre. Computing each requested record once and
sharing it among pixels could amortize attribute resolution. This is a
proposed direction, not an implementation proven to meet +1 ms. Its build,
upload and moving-eye costs need measurement before a full renderer change.
The bounded screens stop at demonstrated correctness failures and no useful
timing gain; no broader impossibility or performance claim follows.

## Reproduction

Final validation: `make test` passed all workspace targets and documentation
tests; the strengthened same-facing side fixture passed a subsequent
targeted check. `make build CARGO_BUILD_JOBS=8` passed with the restored
production renderer. `make lint` and the format check passed;
the initial profiling-clock lint was corrected with an explicit profiling
exception. No changed goldens or simulation dumps remain.

Archived source SHA-256:

* Float patch: `573d51d86821eaf89df7fedca088fd6fb55d162da9afb1fdc8627e5264ee33dc`.
* Packed patch: `b2ad020308529a1c7f5bea229bcd85d5a4120950ee6291dc195a3918653593ab`.

Local float accuracy binary (`target/wp91-float-probe`):
`5316fec7fd7dd1076e6d543391a2690e99aa41c1495be4d8441f48d4d9dc2558`.
Local packed timing binary (`target/wp91-packed-probe`):
`dbcf46c3082a6738285d44af4c1e83bf57505614155ab8592bbbe368c5c0cd61`.
These local binaries are not committed and may be removed by a build sweep.

Run the structural checks and optional dense construction screen:

```sh
cargo test --release --locked -p oxel-render --lib attribute_probe -- --include-ignored --nocapture
```

The two experimental renderer patches are preserved separately under
`games/demo/tests/support/wp91-float-probe.patch` and
`games/demo/tests/support/wp91-packed-probe.patch`, against the baseline
commit above. Apply one to a fresh source export, never both and never
to the live renderer. Each uses the existing demo `timing_report`,
`street_full_probe` and `walk_report` fixtures. Patches are experimental
source archives and do not imply production spec approval. Float street
and full-walk evidence includes the straight-line top branch; the earlier
float timing is only an initial screen.

The unchanged local renderer measured 44.60 ms software / 1.65 ms RTX;
world/composite means were 47.145/5.342 ms and 1.219/0.285 ms respectively.
Software's 312.31 ms worst frame and overlapping diagnostics prevent
interpreting the medians as quiet paired deltas. The packed RTX screen
is +1.44 ms relative to this loaded baseline, already beyond the entire
shared allowance as relative evidence; this is not an acceptance failure
measured in a reserved window. Dense bake's second run was
1.793/22.029/304.358 ms at levels 4/2/0. The bake staleness test,
illustrative arithmetic test and ignored construction screen passed.
