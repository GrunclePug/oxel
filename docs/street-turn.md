# Standing-height street turn

WP-0089 investigation on `21aa1d02b5b4f51abd1733c1b81bbad21db71085`
(the landed terrain attachment correction, without the experimental
containing-triangle lookup). Measurements use lavapipe, the original Haven
camera, 384x216, 120 frames, 0.4 degrees per frame, pitch -4 degrees, morning
light, and the unchanged exact-colour crawl metric. Every completed turn
has 12 re-anchors and zero crawl between re-anchors unless stated otherwise.

## Baseline and slant clamp

The 2026-11-15 stop decision retains the sharp landed renderer. SPEC 8.6
now guards only this original standing-height Haven turn at 3.49% crawl /
1.342% shimmer, about 10% headroom over 3.172% / 1.220%, following the
ridge headroom rule. `make terrain-street` fails beyond either bound or
on any between-anchor crawl; `make terrain-walk` enforces the same bounds.
Other outdoor targets and the pinned valley/ridge near-ground guards stay
unchanged. Historical references below to failure mean the general outdoor
target, not this approved exception.

Primary-texel selection at grazing angles dominates the measured residual.
WP-0091 rejected canonical float and packed grids at 45.75 / 3.11 ms and
50.22 / 3.09 ms (software / RTX), versus a loaded 44.60 / 1.65 ms baseline;
the sparse, branch-aware dynamic field remains unbuilt. Coverage was not
prototyped after that stop. The averaged endpoint, 1.5348% / 0.3724%,
visibly removed detail, so no filtering or renderer change is retained.

The unchanged `make terrain-street` report reproduces 3.1719% crawl and
1.2197% shimmer. Instrumented counts are 300,471 crawl and 115,544 shimmer
out of 9,472,812 considered pixels. With SSAO disabled, they are 275,660 and
84,368 (2.9100% / 0.8906%). The full-look failure therefore persists without
SSAO; differences between these counts are not an additive attribution.

The reversible footprint probe replaces only `max(abs(dot(n, v)), 0.1)`
in `terrain_lod` with the tested clamp. The whole mip bias, point sampler,
dominant projection, material blending, triangle-plane extrapolation,
camera and metric stay unchanged. Lower clamps are diagnostic departures
from SPEC 7.6, not retained changes.

| Slant clamp | Full crawl % | Full shimmer % | SSAO-off crawl % | SSAO-off shimmer % |
|---|---:|---:|---:|---:|
| 0.1 | 3.1719 | 1.2197 | 2.9100 | 0.8906 |
| 0.05 | 3.1402 | 1.1888 | 2.8783 | 0.8597 |
| 0.02 | 3.1402 | 1.1888 | incomplete | incomplete |
| 0.01 | 3.1402 | 1.1888 | 2.8783 | 0.8597 |
| 0.001 | 3.1402 | 1.1888 | 2.8783 | 0.8597 |

At 0.05 the full counts are 297,465 / 112,617, SSAO-off 272,653 /
81,440, with the same denominator. The 0.02 full counts are identical.
The first sweep exited with signal 15 (exit 143) during the 0.02 SSAO-off
run. No completed result is claimed for that run. Temporary edits were
restored before resuming the remaining grid points.

The baseline and 0.05 first-frame captures were inspected. Both show the
same near-ground texture detail; the altered clamp changes the distant
grazing strip only slightly. This small improvement does not explain or
resolve the street failure.

## Composite-centre knockout

This probe carries `dot(p - in.rel_pos, oct_decode(oct))` in the unused
ambient HDR alpha channel, marks terrain with mask bit 4, and adds that
normal component to the composite centre. Its tangent offsets and
half-rounded normal axes are unchanged. It changes no primary selection,
lighting inputs, materials or geometry. It is a reversible diagnostic
attachment extension, not a retained SPEC 7.6 change.

The full look measures 302,443 crawl / 126,026 shimmer / 9,472,812
considered (3.1927% / 1.3304%). Without SSAO it reproduces baseline counts
exactly, 275,660 / 84,368. Carrying the missing component alone therefore
does not solve the failure: screen-space AO still resamples the newly
rasterized depth image. The increase is evidence against retaining this
extension as the street fix, not evidence that the discarded component is
correct.

Both tests completed successfully. The script then failed when copying
a capture onto itself; its `finally` restored both shaders and the test
fixture. The already-written result log remains valid. The copy was fixed
without repeating the unchanged measurement.

Near-ground captures at frames 0 and 60:

* Baseline: [frame 0](street-turn/baseline-0.png),
  [frame 60](street-turn/baseline-60.png).
* Normal-offset diagnostic: [frame 0](street-turn/normal-offset-0.png),
  [frame 60](street-turn/normal-offset-60.png).

Both normal-offset captures were inspected: near-field detail remains,
but the AO differences are too small to judge from a still. No golden
was changed.

## Triangle-normal footprint

This independent probe restores the normal-offset extension, then replaces
the `n0` arguments in both `terrain_lod` calls with
`normalize(cross(dp_dx, dp_dy))`. Projection choice, attribute extrapolation
and the normal used for shading and the attachment remain unchanged.

Full look: 300,456 crawl / 115,527 shimmer / 9,472,812 considered
(3.1718% / 1.2196%). SSAO off: 275,645 / 84,351
(2.9099% / 0.8905%). Both lose only 17 shimmer pixels against baseline.
Using the interpolated normal for the footprint is therefore not the
dominant cause on this path. Both tests passed, and production was restored.

## Re-anchor threshold grid

The last probe changes only `cfg.stabilizer.theta` in the turn fixture;
phi remains 3 degrees, lattice 2 degrees. Full shading and the original
camera, frame count, resolution, view distance and metric remain. The
canvas margin grows with theta as the existing stabilizer requires, so
considered counts differ. No threshold change is retained.

| Theta (degrees) | Crawl % | Shimmer % | Considered | Crawl | Shimmer | Re-anchors |
|---|---:|---:|---:|---:|---:|---:|
| 3 | 3.1719 | 1.2197 | 9472812 | 300471 | 115544 | 12 |
| 5 | 2.0802 | 0.8047 | 9519812 | 198030 | 76602 | 8 |
| 8 | 1.2896 | 0.4965 | 9659964 | 124572 | 47960 | 5 |
| 12 | 0.7481 | 0.2899 | 9929051 | 74277 | 28786 | 3 |
| 16 | 0.4781 | 0.1844 | 10336286 | 49414 | 19062 | 2 |
| 24 | 0.2036 | 0.0766 | 11804184 | 24029 | 9041 | 1 |

Every point has zero crawl between re-anchors. Sixteen degrees is the
smallest **tested** passing threshold, not a proven minimum. Its
[frame 0](street-turn/theta-16-0.png) and
[frame 60](street-turn/theta-16-60.png) captures were inspected. Detail is
retained, but the anchor and hence canonical capture framing differ at
frame 60. These stills do not validate display distortion in motion.

Reducing rerasterization frequency lowers the street residual. This does
not establish its precise primary-key mechanism, nor prove there is no
solution at 3 degrees. The clamp, triangle-normal and composite-offset
probes exclude three concrete candidate fixes on the landed tree. The
historical exact-key correlations remain evidence from the rejected
lookup, not measurements on this current renderer.

A 16-degree prototype would change SPEC 8.3's default and the settled M1
gate, and needs approval. It has not been
validated against valley/ridge, dump identity, the frame-time delta or
display warp. The larger canvas is a material performance concern to
measure in a reserved window after other validation. The street's targets
and the prohibition on colour history stay unchanged.

## Round 1 reproduction and disposition (historical)

The production report is `make terrain-street`; the independent knockout
is `cargo test --release -p oxel-demo --test terrain street_ssao_probe --
--ignored --nocapture`. These report passing test execution, not passing
street targets. All grids use the same `turn_crawl_with_ssao` fixture.
For reproduction in a disposable export of the pinned commit, make the
single substitutions described above, then run these two reports. For
the theta grid set `cfg.stabilizer.theta = theta.to_radians()` before
constructing the renderer. Read counts from `Turn.total` and re-anchors
from `Turn.rebases`; capture `r.capture` immediately after render at ticks
0 and 60. Restore each probe before the next. No experimental lookup is
applied. Raw local logs are under `target/wp89-probes`.

Production is byte-for-byte restored. No goldens, SPEC, version or
simulation code changed. The threshold candidate has no approval. Round 2 below replaces that
round 1 disposition with landed-renderer attribution. Full workspace checks,
valley/ridge measurements, dump and reserved-window performance checks
remain outstanding; no acceptance or WPO verification pass is claimed.


## Round 2: exact keys on the landed renderer

The diagnostic uses the current triangle-plane extrapolation, never the
historical containing-triangle lookup. Theta and phi remain 3 degrees,
lattice 2 degrees; camera, look, 120 frames and metric are unchanged.
Every diagnostic pass asserts identical depth to the ordinary frame.
Restoring the ordinary pipeline also asserts identical full-look colour.
The original full-look and SSAO-off counts are pinned assertions, not
derived from the new results. Both assertions pass, as does zero crawl
between anchors. All actual shimmer pixels are terrain under 1 km at
re-anchors.

Keys preserve the actual local integer texel selected by floor(uv/cell),
then add the exact integer patch origin in mip texels. The patch origin
is recovered from its camera-relative translation plus the fixed eye and
rounded to its 32 m lattice; no shaded position is rounded into an identity.
Projection axis, sign and whole mip form the third integer. Each f32 word
travels as four byte-valued half channels, preserving all bits. The initial
run added the origin before floor; it reproduced counts but 28 local
four-key matches differed through rounding. Only the corrected run below
is used for attribution.

Classes are disjoint, in order: exact key among the metric four samples;
otherwise same projection/sign and mip among those samples; otherwise
same projection/sign at a different mip; otherwise different projection.
Missing-anywhere counts search the entire previous terrain image. They do
not prove that a current texel ought to have been visible previously.
Distance bins use the current unsnapped view distance. The footprint
information is selected world texel width and the unclamped surface/view
cosine, rather than a screen derivative estimate.

For an exact key present anywhere, compare the closest shaded centre
among its previous occurrences: position tolerance 0.1 mm, other fields
0.00001. This is a correlation, not proof of equal triangles. Attribute
columns are position, geometric normal, albedo, mapped normal, direct and
indirect light. Counts are non-additive. SSAO-off overlap and full
ray/distance/half-offset composite reconstruction error remain separate.

Corrected raw report:

```text
full CrawlCount { considered: 9472812, crawl: 300471, shimmer: 115544 }
SSAO-off CrawlCount { considered: 9472812, crawl: 275660, shimmer: 84368 }
anchors 12
classes exact-four/same-projection-mip/different-mip/different-projection [40106, 75381, 0, 57]
missing-anywhere by class [0, 44516, 0, 55]
distance <5/<10/<30/<100/rest [[47, 4388, 0, 0], [0, 6171, 0, 0], [35, 5572, 0, 0], [360, 4369, 0, 0], [39664, 54881, 0, 57]]
matched 70973; changed position/geo-normal/albedo/mapped-normal/direct/indirect [20633, 13526, 10752, 13631, 13451, 10313]
residual also-shimmer-SSAO-off/composite-error>1mm/unused [83983, 96132, 0]
texel-width-m [0.03125, 4.0]; slant [0.0010281354, 0.60675573]
mip classes [[0, 0, 0, 0], [0, 0, 0, 0], [24, 1064, 0, 0], [23, 2904, 0, 0], [0, 3205, 0, 0], [0, 2863, 0, 0], [0, 2668, 0, 0], [4, 2597, 0, 0], [32, 2920, 0, 0], [40023, 57160, 0, 57]]
projection/sign classes [[0, 0, 0, 0], [0, 0, 0, 0], [0, 0, 0, 0], [18222, 65425, 0, 26], [0, 0, 0, 0], [21884, 9956, 0, 31]]
matching changes by class [[13370, 10062, 8443, 10072, 9968, 8760], [7262, 3463, 2308, 3558, 3482, 1552], [0, 0, 0, 0, 0, 0], [1, 1, 1, 1, 1, 1]]
```

The dominant selection class is a different texel at the same projection
and mip (75,381 / 115,544 shimmer pixels). Only 57 require a different
projection; none require a mip-only mismatch. 94,602 shimmer pixels lie
at least 100 m away and 97,240 use the maximum mip 9 (4 m texels).
44,571 lack an exact previous key anywhere. Matching-key attribute
differences remain substantial, unlike the historical lookup experiment;
they must not be assumed solved by changing selection.

This motivates one reversible minification probe: lift only terrain_lod's
maximum from 9 through 13. A wide material repeats every 64 m and is sampled
at L-4; clamping L to 9 limits it to mip 5 despite larger grazing footprints.
The near texture naturally clamps to its last mip. This probe isolates the
grid cap without changing the slant clamp, normal, offsets, re-anchor
frequency or whole-level bias. It is diagnostic, not acceptance.

### Expanded-grid result

All points retain 9,472,812 considered pixels, twelve anchors and zero
between-anchor crawl. Full/SSAO-off exact crawl and shimmer counts:

| Maximum L | Full crawl | Full shimmer | SSAO-off crawl | SSAO-off shimmer |
|---|---:|---:|---:|---:|
| 9 | 300471 | 115544 | 275660 | 84368 |
| 10 | 280033 | 99491 | 239968 | 55617 |
| 11 | 278882 | 98476 | 236913 | 53821 |
| 12 | 279422 | 98980 | 237521 | 54468 |
| 13 | 279471 | 99043 | 237613 | 54555 |

The cap contributes, but expanding the snap grid is insufficient: the best
full result is cap 11 at 2.9440% crawl / 1.0396% shimmer. At cap 13 it is
2.9502% / 1.0456%; removing SSAO still gives 2.5084% / 0.5759%.
Neither is an acceptance configuration. Baseline and cap-10 frame 60 were
inspected: foreground detail remains, the grazing strip is smoother,
but this still cannot establish motion stability.

The initial cap-9 full report passed before a capture-copy path error:
the test working directory was games/demo. The finally block restored
both sources. Corrected copying and resumed caps 10-13 all completed.
The second experiment holds the original snap grid (at most L=9), while
sampling primary and secondary maps at the extended eye-derived level.
This separates material filtering from longer plane extrapolation and
the composite offsets it produces. It intentionally decouples shading
and snap levels for diagnosis; it is not an approved sampling contract.

### Filtering with the original snap grid

| cap | Full crawl | Full shimmer | SSAO-off crawl | SSAO-off shimmer |
|---|---:|---:|---:|---:|
| 10 | 290719 | 103805 | 265915 | 73434 |
| 11 | 287053 | 99123 | 262124 | 68892 |
| 12 | 286921 | 99005 | 261979 | 68811 |
| 13 | 286920 | 99001 | 261981 | 68810 |

### Additional material filtering with the original snap grid

| bias | Full crawl | Full shimmer | SSAO-off crawl | SSAO-off shimmer |
|---|---:|---:|---:|---:|
| 1 | 232729 | 78895 | 206625 | 49533 |
| 2 | 202953 | 69876 | 175670 | 40989 |
| 3 | 186093 | 63848 | 158384 | 35359 |
| 4 | 175701 | 59538 | 147158 | 31179 |

### SSAO grazing ray/plane intersection

With the filtering-only cap-13 configuration held, lower only the consumer
intersection threshold from 0.05. The normal attachment, offset and taps
remain unchanged. No SSAO-off repetition is needed: that path never calls
this function. Full-look exact counts:

- 0.000001: 287013 crawl / 99088 shimmer.
- 0.0001: 287013 crawl / 99088 shimmer.
- 0.001: 287013 crawl / 99088 shimmer.
- 0.01: 286992 crawl / 99070 shimmer.

### Triangle-plane attachment and fully averaged endpoint

This changes only the terrain normal attachment to the actual rasterized
triangle normal, oriented with the original smooth normal, then half-rounded
before choosing the offset axes. BRDF normal, footprint normal, weights and
geometry are unchanged. Unlike the earlier triangle-normal footprint probe,
this tests the plane reconstructed by SSAO. Unlike the earlier normal-offset
extension, it keeps the existing attachment layout and two offsets.

Full-look counts, all with 9,472,812 considered pixels, twelve re-anchors
and zero between-anchor crawl:

| Extra material mip levels | Crawl | Shimmer |
|---|---:|---:|
| 0 | 278618 | 89310 |
| 4 | 150976 | 35640 |
| 5 | 148732 | 35426 |
| 6 | 146788 | 35323 |
| 7 | 145392 | 35279 |
| 8 | 145392 | 35279 |
| 13 | 145392 | 35279 |

The material endpoint is constant at levels +7, +8 and +13: 1.5348% crawl
and 0.3724% shimmer. Whole material maps are averaged away, yet shimmer
still fails. This bounds this filtering family, not every possible renderer.
The +4 material-only frame was inspected and visibly loses foreground
surface detail; it is not a suitable retained correction.

Inspected diagnostic frame 60 comparisons, with matching frame 0 captures:

* [Original](street-turn/baseline-60.png).
* [Expanded grid cap 10](street-turn/expanded-cap-10-60.png).
* [Filtering cap 13, original grid](street-turn/filter-cap-13-60.png).
* [Four extra filtering levels](street-turn/filter-bias-4-60.png).

Exact-key endpoint report, with the actual triangle-plane attachment and
all primary and secondary material reads fixed to level 13. Primary snap
keys and geometry retain their original rules. Geometry and pipeline
restoration assertions still run; the endpoint full counts are independently
pinned to the completed sweep. Its SSAO-off counts are measured, not pinned
to the original renderer. These are diagnostic counts, never acceptance:

```text
full CrawlCount { considered: 9472812, crawl: 145392, shimmer: 35279 }
SSAO-off CrawlCount { considered: 9472812, crawl: 141574, shimmer: 30818 }
anchors 12
classes exact-four/same-projection-mip/different-mip/different-projection [10820, 24420, 0, 39]
missing-anywhere by class [0, 15149, 0, 37]
distance <5/<10/<30/<100/rest [[42, 750, 0, 0], [2, 514, 0, 0], [27, 724, 0, 0], [385, 1057, 0, 0], [10364, 21375, 0, 39]]
matched 20093; changed position/geo-normal/albedo/mapped-normal/direct/indirect [10596, 8471, 4226, 8521, 8432, 6948]
residual also-shimmer-SSAO-off/composite-error>1mm/unused [30486, 1228, 0]
texel-width-m [0.03125, 4.0]; slant [0.0010281354, 0.603145]
mip classes [[0, 0, 0, 0], [0, 0, 0, 0], [26, 341, 0, 0], [16, 381, 0, 0], [1, 308, 0, 0], [1, 202, 0, 0], [12, 228, 0, 0], [3, 395, 0, 0], [15, 356, 0, 0], [10746, 22209, 0, 39]]
projection/sign classes [[0, 0, 0, 0], [0, 0, 0, 0], [0, 0, 0, 0], [2110, 20143, 0, 19], [0, 0, 0, 0], [8710, 4277, 0, 20]]
matching changes by class [[7561, 7007, 3462, 7009, 6974, 6181], [3034, 1463, 763, 1511, 1457, 766], [0, 0, 0, 0, 0, 0], [1, 1, 1, 1, 1, 1]]
```

### Diagnostic archive and validation limits

Production renderer, shaders and terrain fixture rendering inputs remain
those of the pinned landed commit. The archived readback patch contains only the
diagnostic pipeline transport and module inclusion; it contains no terrain
lookup, shading correction, threshold or sampling change. The historical
street-diagnosis patch was read for technique and never applied.

For exact baseline diagnosis, use a disposable export of
`21aa1d02b5b4f51abd1733c1b81bbad21db71085`. Copy
`docs/street-turn/landed-exact-readback.patch` there. The self-contained
patch includes the diagnostic module; no diagnostic module or hooks remain
in the live test tree. From that export only:

```sh
git apply --check landed-exact-readback.patch
git apply landed-exact-readback.patch
cargo test --release -p oxel-demo --test terrain street_exact_keys -- --ignored --nocapture
```

For probe reproduction, apply only the substitutions described in the
tables above. Extended sampling keeps `lod=min(footprint_lod,9)` for the
snap; primary reads use `min(footprint_lod+bias,13)` and secondary reads
their own extended level plus that bias. The endpoint fixes both read
levels to 13. Triangle-plane attachment uses the normalized cross product
of the local position derivatives, flipped to agree with the smooth normal.
Neither probe is an acceptance configuration.

Historical validation before the stop decision: baseline exact diagnosis
passed twice; the corrected-key run took 55.41 s.
Scoped release Clippy on the active diagnostic fixture passed. All completed
probe tests passed their execution assertions, which are reports, not the
street targets. Source restoration and diff checks pass. No goldens, version,
SPEC, simulation, commit or push changed. No workspace test/build, valley or
ridge acceptance, dump comparison, quiet timing or WPO verification is claimed.
No quiet window was requested for rejected probes.

## Round 2 disposition

The original renderer still fails. The fully averaged endpoint also fails,
so removing material detail is neither sufficient nor visually acceptable.
At that endpoint, 24,420 shimmer pixels still have another texel among
the four samples at the same projection and mip, while 10,820 have an
exact key there. Among keys found anywhere previously, 8,432 direct-light
values and 8,471 geometric normals change. The composite reconstruction
error above 1 mm falls to 1,228 pixels. These measured classes support
investigating both canonical attributes and footprint coverage; they do
not prove a unique cause or replacement rule.

The next proposed prototype would resolve attributes at canonical global
texel centres and filter their surface-footprint coverage. That replaces
the specified derivative extrapolation in SPEC 7.11 and the centre-only
sampling contract in 7.6, so it requires an explicit design decision.
Recommend keeping the original 3-degree thresholds, original look and
all targets during that prototype. No smallest passing sampling rule has
been established; no claim is made that every untested implementation
under the present contract must fail. The earlier theta-16 result remains
re-anchor-frequency evidence without display-resolution motion validation.

That historical contract block was resolved by the 11:35 stop decision:
no canonical base survived WP-0091, so no coverage experiment follows.
The scoped SPEC 8.6 exception above retains the sharp result. The archived
diagnostic patch passes `git apply --check` against its pinned export and
recreates the original diagnostic module exactly. No quiet timing window
is needed because renderer inputs are unchanged.

## Retained guard validation (2026-11-15)

`make terrain-street` passes: 3.1719% crawl / 1.2197% shimmer and zero
between-anchor crawl. The full terrain walk reproduces the landed counts:

| Path | Crawl / shimmer | Near shimmer / considered |
|---|---|---|
| Valley, combined | 0.927% / 0.148% | 100246 / 71938626 |
| Ridge, combined | 0.899% / 0.183% | 15748 / 10691078 |
| Street, original 120 frames | 3.172% / 1.220% | 115544 / 9472812 |

All three report zero between-anchor crawl. The existing near ceilings
remain 116045 / 71938626 and 15748 / 10691078. The loaded timing output
from the walk is incidental, not a new performance claim. `make build`
passes. The archived patch still applies after WPO whitespace fixers.
Inspected baseline and +4-filter frame-60 captures again: the latter
removes ground detail, supporting retention of the sharp baseline.

WPO verification passes formatting and workspace Clippy. The explicit
workspace `make test` was terminated with exit 143 during its final preview
target, without an assertion failure. All preceding targets passed;
inventory confirmed only preview and the body_proto example remained.
Their scoped completion passes (3 preview tests, 3 example tests), as do
workspace doc tests. This validates every test target across split runs;
it is not an uninterrupted `make test` pass. Existing goldens and pinned
dump checks passed without changes.
