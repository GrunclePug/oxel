# Terrain attachment validation and historical experiments

Baseline: `df276b46ab`. Production retains only the oct-normal/tangent-offset correction.

| View | Unchanged crawl / shimmer % | Contract-only crawl / shimmer % | Near shimmer pixels / considered | Far shimmer % |
|---|---:|---:|---:|---:|
| Valley, 600 slow + 300 medium | 0.950 / 0.170 | 0.927 / 0.148 | 100246 / 71938626 | 5.918 |
| Ridge, same turns | 0.900 / 0.183 | 0.899 / 0.183 | 15748 / 10691078 | 0.195 |
| Street, 120 medium | 2.921 / 0.900 | 3.172 / 1.220 | 115544 / 9472812 | no considered pixels |

All between-anchor crawl counts are zero. Both overall acceptance bounds
and both current exact near-band guards pass. The street still fails its
unchanged WP-0089 targets; it is not an acceptance gate here.


Full workspace targets, documentation tests, locked release build, pinned dumps and 17 inspected goldens passed in round 9. WPO verify passed in rounds 20 and 30. Criterion 4 is settled by the 2026-11-15 exception: RTX passes the confirmation gate, and the lavapipe delta limit is waived for this correctness fix only. Failed software measurements and unresolved full-look attribution remain recorded below.

## Valid contract-only quiet pairs

| Pair | Lavapipe baseline / after / delta ms | RTX baseline / after / delta ms |
|---|---|---|
| 1 | 32.25 / 34.00 / +1.75 | 1.36 / 1.39 / +0.03 |
| 2 | 32.39 / 32.74 / +0.35 | 1.36 / 1.40 / +0.04 |
| 3 | 32.20 / 32.88 / +0.68 | 1.36 / 1.40 / +0.04 |

Pair 1 fails the 1 ms gate. The conflicting round-13 second pair is excluded. Stage means are attribution leads, not additive components of pooled medians. The first after median moves most; no per-shot samples were retained, so neither shot-level attribution nor outlier exclusion is supported.

### wp71-contract-validation/quiet-round13

```text
1-baseline-host.txt
load (1/5/15): (0.1875, 2.10400390625, 18.232421875); fresh CPU busy: 0.31%; CPUs: 32
1-baseline-times.txt
stage means: shadows 0.039 ms, world 32.242 ms, composite 2.077 ms
times llvmpipe (LLVM 23.1.4, 256 bits), view 6000 m: gpu median 32.25 ms, worst 51.94 ms; cpu prepare+encode median 0.48 ms; first frame (all patches built) cpu median 53.9 ms, worst 65.4 ms
stage means: shadows 0.001 ms, world 1.148 ms, composite 0.232 ms
times NVIDIA GeForce RTX 4080, view 12000 m: gpu median 1.36 ms, worst 2.31 ms; cpu prepare+encode median 0.35 ms; first frame (all patches built) cpu median 49.1 ms, worst 57.2 ms
2-after-host.txt
load (1/5/15): (2.791015625, 2.51904296875, 17.2822265625); fresh CPU busy: 0.37%; CPUs: 32
2-after-times.txt
stage means: shadows 0.038 ms, world 32.860 ms, composite 2.461 ms
times llvmpipe (LLVM 23.1.4, 256 bits), view 6000 m: gpu median 34.00 ms, worst 53.78 ms; cpu prepare+encode median 0.49 ms; first frame (all patches built) cpu median 52.8 ms, worst 68.0 ms
stage means: shadows 0.001 ms, world 1.145 ms, composite 0.268 ms
times NVIDIA GeForce RTX 4080, view 12000 m: gpu median 1.39 ms, worst 2.79 ms; cpu prepare+encode median 0.36 ms; first frame (all patches built) cpu median 49.5 ms, worst 56.3 ms
3-baseline-host.txt
load (1/5/15): (1.68798828125, 2.25390625, 16.26513671875); fresh CPU busy: 12.49%; CPUs: 32
3-baseline-times.txt
stage means: shadows 0.039 ms, world 32.452 ms, composite 2.080 ms
times llvmpipe (LLVM 23.1.4, 256 bits), view 6000 m: gpu median 31.84 ms, worst 53.97 ms; cpu prepare+encode median 0.49 ms; first frame (all patches built) cpu median 55.9 ms, worst 68.9 ms
stage means: shadows 0.001 ms, world 1.140 ms, composite 0.227 ms
times NVIDIA GeForce RTX 4080, view 12000 m: gpu median 1.35 ms, worst 2.05 ms; cpu prepare+encode median 0.36 ms; first frame (all patches built) cpu median 49.9 ms, worst 57.3 ms
4-after-host.txt
load (1/5/15): (2.02587890625, 2.2880859375, 15.39990234375); fresh CPU busy: 0.37%; CPUs: 32
4-after-times.txt
stage means: shadows 0.038 ms, world 32.617 ms, composite 2.439 ms
times llvmpipe (LLVM 23.1.4, 256 bits), view 6000 m: gpu median 32.51 ms, worst 54.44 ms; cpu prepare+encode median 0.47 ms; first frame (all patches built) cpu median 54.3 ms, worst 66.8 ms
baseline: 0465334a6568894f091b54a96a430234b2da1c720ed51d1a55211d47385ce668
after: 9ba716924b5caefd9ad6761227e2caace9752ba8162eb77f8aafa1765193a6a9
harness_sha256: bf3bb59d51524b5d35e4a60965796ed078c0402ef80a789d56f8ea75df481587
```

### wp71-contract-validation/quiet-round17

```text
1-baseline-host.txt
load (1/5/15): (0.26220703125, 0.36279296875, 3.7412109375); fresh CPU busy: 0.31%; CPUs: 32
1-baseline-times.txt
stage means: shadows 0.044 ms, world 32.281 ms, composite 2.053 ms
times llvmpipe (LLVM 23.1.4, 256 bits), view 6000 m: gpu median 32.39 ms, worst 53.30 ms; cpu prepare+encode median 0.45 ms; first frame (all patches built) cpu median 52.8 ms, worst 67.1 ms
stage means: shadows 0.001 ms, world 1.145 ms, composite 0.237 ms
times NVIDIA GeForce RTX 4080, view 12000 m: gpu median 1.36 ms, worst 2.30 ms; cpu prepare+encode median 0.36 ms; first frame (all patches built) cpu median 49.5 ms, worst 55.8 ms
2-after-host.txt
load (1/5/15): (0.66748046875, 0.47021484375, 3.5810546875); fresh CPU busy: 0.28%; CPUs: 32
2-after-times.txt
stage means: shadows 0.038 ms, world 32.616 ms, composite 2.422 ms
times llvmpipe (LLVM 23.1.4, 256 bits), view 6000 m: gpu median 32.74 ms, worst 52.81 ms; cpu prepare+encode median 0.47 ms; first frame (all patches built) cpu median 52.4 ms, worst 70.6 ms
stage means: shadows 0.001 ms, world 1.136 ms, composite 0.270 ms
times NVIDIA GeForce RTX 4080, view 12000 m: gpu median 1.40 ms, worst 2.10 ms; cpu prepare+encode median 0.35 ms; first frame (all patches built) cpu median 49.0 ms, worst 56.0 ms
3-baseline-host.txt
load (1/5/15): (2.04345703125, 0.9482421875, 3.53369140625); fresh CPU busy: 0.31%; CPUs: 32
3-baseline-times.txt
stage means: shadows 0.038 ms, world 32.431 ms, composite 2.094 ms
times llvmpipe (LLVM 23.1.4, 256 bits), view 6000 m: gpu median 32.20 ms, worst 51.92 ms; cpu prepare+encode median 0.48 ms; first frame (all patches built) cpu median 53.2 ms, worst 72.8 ms
stage means: shadows 0.001 ms, world 1.137 ms, composite 0.226 ms
times NVIDIA GeForce RTX 4080, view 12000 m: gpu median 1.36 ms, worst 1.98 ms; cpu prepare+encode median 0.36 ms; first frame (all patches built) cpu median 49.0 ms, worst 57.0 ms
4-after-host.txt
load (1/5/15): (1.326171875, 0.9560546875, 3.3720703125); fresh CPU busy: 0.25%; CPUs: 32
4-after-times.txt
stage means: shadows 0.038 ms, world 32.719 ms, composite 2.449 ms
times llvmpipe (LLVM 23.1.4, 256 bits), view 6000 m: gpu median 32.88 ms, worst 55.19 ms; cpu prepare+encode median 0.48 ms; first frame (all patches built) cpu median 52.8 ms, worst 68.4 ms
stage means: shadows 0.001 ms, world 1.146 ms, composite 0.269 ms
times NVIDIA GeForce RTX 4080, view 12000 m: gpu median 1.40 ms, worst 2.10 ms; cpu prepare+encode median 0.35 ms; first frame (all patches built) cpu median 49.0 ms, worst 57.2 ms
baseline: 0465334a6568894f091b54a96a430234b2da1c720ed51d1a55211d47385ce668
after: 9ba716924b5caefd9ad6761227e2caace9752ba8162eb77f8aafa1765193a6a9
harness_sha256: bf3bb59d51524b5d35e4a60965796ed078c0402ef80a789d56f8ea75df481587
```

### wp71-lookup-experiment/terrain-quiet

```text
1-baseline-host.txt
load (1/5/15): (5.578125, 3.19140625, 6.26318359375); fresh CPU busy: 0.50%; CPUs: 32
1-baseline-times.txt
times llvmpipe (LLVM 23.1.4, 256 bits), view 6000 m: gpu median 31.51 ms, worst 51.09 ms; cpu prepare+encode median 0.49 ms; first frame (all patches built) cpu median 54.3 ms, worst 67.9 ms
times NVIDIA GeForce RTX 4080, view 12000 m: gpu median 1.36 ms, worst 3.68 ms; cpu prepare+encode median 0.37 ms; first frame (all patches built) cpu median 49.6 ms, worst 58.0 ms
2-after-host.txt
load (1/5/15): (3.02587890625, 2.86767578125, 5.97412109375); fresh CPU busy: 0.72%; CPUs: 32
2-after-times.txt
times llvmpipe (LLVM 23.1.4, 256 bits), view 6000 m: gpu median 46.32 ms, worst 65.72 ms; cpu prepare+encode median 0.50 ms; first frame (all patches built) cpu median 60.2 ms, worst 78.4 ms
times NVIDIA GeForce RTX 4080, view 12000 m: gpu median 3.34 ms, worst 5.75 ms; cpu prepare+encode median 0.39 ms; first frame (all patches built) cpu median 53.3 ms, worst 63.6 ms
3-baseline-host.txt
load (1/5/15): (2.65576171875, 2.79541015625, 5.76953125); fresh CPU busy: 0.50%; CPUs: 32
3-baseline-times.txt
times llvmpipe (LLVM 23.1.4, 256 bits), view 6000 m: gpu median 31.89 ms, worst 51.75 ms; cpu prepare+encode median 0.47 ms; first frame (all patches built) cpu median 54.9 ms, worst 70.6 ms
times NVIDIA GeForce RTX 4080, view 12000 m: gpu median 1.37 ms, worst 3.75 ms; cpu prepare+encode median 0.36 ms; first frame (all patches built) cpu median 49.1 ms, worst 57.7 ms
4-after-host.txt
load (1/5/15): (1.69384765625, 2.50830078125, 5.48388671875); fresh CPU busy: 0.37%; CPUs: 32
4-after-times.txt
times llvmpipe (LLVM 23.1.4, 256 bits), view 6000 m: gpu median 46.26 ms, worst 67.09 ms; cpu prepare+encode median 0.49 ms; first frame (all patches built) cpu median 61.8 ms, worst 77.2 ms
times NVIDIA GeForce RTX 4080, view 12000 m: gpu median 3.05 ms, worst 6.68 ms; cpu prepare+encode median 0.38 ms; first frame (all patches built) cpu median 53.6 ms, worst 66.1 ms
```

### wp71-lookup-experiment/terrain-cost

```text
frozen-morph-times.txt
stage means: shadows 0.111 ms, world 121.878 ms, composite 15.263 ms
times llvmpipe (LLVM 23.1.4, 256 bits), view 6000 m: gpu median 67.43 ms, worst 856.18 ms; cpu prepare+encode median 0.80 ms; first frame (all patches built) cpu median 84.1 ms, worst 406.4 ms
stage means: shadows 0.001 ms, world 2.923 ms, composite 0.283 ms
times NVIDIA GeForce RTX 4080, view 12000 m: gpu median 3.27 ms, worst 6.59 ms; cpu prepare+encode median 0.56 ms; first frame (all patches built) cpu median 75.5 ms, worst 89.6 ms
full-times.txt
stage means: shadows 0.104 ms, world 78.697 ms, composite 7.384 ms
times llvmpipe (LLVM 23.1.4, 256 bits), view 6000 m: gpu median 51.94 ms, worst 623.45 ms; cpu prepare+encode median 0.64 ms; first frame (all patches built) cpu median 72.4 ms, worst 452.0 ms
stage means: shadows 0.001 ms, world 2.708 ms, composite 0.284 ms
times NVIDIA GeForce RTX 4080, view 12000 m: gpu median 3.30 ms, worst 5.58 ms; cpu prepare+encode median 0.45 ms; first frame (all patches built) cpu median 60.4 ms, worst 69.1 ms
no-lookup-no-offset-times.txt
stage means: shadows 0.084 ms, world 41.032 ms, composite 4.021 ms
times llvmpipe (LLVM 23.1.4, 256 bits), view 6000 m: gpu median 38.89 ms, worst 187.19 ms; cpu prepare+encode median 0.64 ms; first frame (all patches built) cpu median 70.6 ms, worst 186.9 ms
stage means: shadows 0.001 ms, world 1.204 ms, composite 0.277 ms
times NVIDIA GeForce RTX 4080, view 12000 m: gpu median 1.40 ms, worst 3.32 ms; cpu prepare+encode median 0.41 ms; first frame (all patches built) cpu median 60.5 ms, worst 71.4 ms
no-lookup-times.txt
stage means: shadows 0.066 ms, world 40.080 ms, composite 3.795 ms
times llvmpipe (LLVM 23.1.4, 256 bits), view 6000 m: gpu median 40.37 ms, worst 230.65 ms; cpu prepare+encode median 0.63 ms; first frame (all patches built) cpu median 72.3 ms, worst 139.7 ms
stage means: shadows 0.001 ms, world 1.226 ms, composite 0.283 ms
times NVIDIA GeForce RTX 4080, view 12000 m: gpu median 1.41 ms, worst 3.79 ms; cpu prepare+encode median 0.44 ms; first frame (all patches built) cpu median 65.4 ms, worst 82.6 ms
same-triangle-times.txt
stage means: shadows 0.080 ms, world 72.032 ms, composite 6.377 ms
times llvmpipe (LLVM 23.1.4, 256 bits), view 6000 m: gpu median 53.31 ms, worst 599.02 ms; cpu prepare+encode median 0.63 ms; first frame (all patches built) cpu median 68.9 ms, worst 442.9 ms
stage means: shadows 0.001 ms, world 2.717 ms, composite 0.273 ms
times NVIDIA GeForce RTX 4080, view 12000 m: gpu median 3.35 ms, worst 6.30 ms; cpu prepare+encode median 0.40 ms; first frame (all patches built) cpu median 58.6 ms, worst 70.8 ms
```

Historical lookup hashes (distinct from contract-only binaries):

* baseline_executable_sha256: `767b4fe66828233a6c0731de9486fd126a4bad764f52e3df8205fa26f2302ca9`
* after_executable_sha256: `bc1b4795b63e021fe94ec192b2d886cfdc04f1c0ea458ed87f5b376adb61a43a`
* identical_times_sha256: `f0ecb5c624decf3e628af2650e1d41f2da414bca15e9d26b2fd3a99d382f61cb`

## Lookup cost breakdown (rejected experiment)

| Probe | Software total median ms | RTX total median ms | RTX world / composite mean ms |
|---|---|---|---|
| Full lookup and offset | 51.94 | 3.30 | 2.708 / 0.284 |
| Lookup disabled, offset retained | 40.37 | 1.41 | 1.226 / 0.283 |
| Lookup and offset disabled | 38.89 | 1.40 | 1.204 / 0.277 |
| Same-raster-triangle interpolation shortcut | 53.31 | 3.35 | 2.717 / 0.273 |
| Lookup morph frozen to zero | 67.43 | 3.27 | 2.923 / 0.283 |

The knockouts change the specified shading and are diagnostic only. The
shortcut checked both points inside the same grid triangle, excluding
grid edges and skirts, and kept the full search elsewhere. The forced
neighbour and failed-side regression passed (1.41 s), but it showed no
timing benefit. Frozen morph eliminates morph calculations and target
attribute reads; it also changes the surface and is not a valid optimization.
Neither experiment demonstrates useful savings; all were reverted.

The full versus no-lookup hardware probe attributes about 1.48 ms of world
time to lookup, while removing the offset changes composite by 0.006 ms.
Software stage means are distorted by outliers (full world 78.697 ms,
worst total frame 623.45 ms), so they cannot support precise attribution.
Even the paired quiet regression needs roughly 93% of the added software
cost removed to meet +1 ms. One iteration fetches three 14-word vertices
(42 packed words), computes three eye morphs, and unpacks/blends normals
and weights. Side lookup permits 16 iterations (up to 672 vertex words),
plus header reads and a selected-patch scan on crossings. These are static
bounds, not measured per-pixel iteration distributions. Divergence limiting
the shortcut is a hypothesis; it was not isolated.


## Historical street diagnosis and filtering trials

The historical diagnosis runs only in a pinned source export; see [archive instructions](README.md). Output geometry and exact file hashes were checked before archiving.

The full historical lookup look reproduces 295104 crawl / 107608 shimmer
pixels of 9472812 considered (3.1153% / 1.1360%). All failing pixels are
terrain under 1 km at re-anchors; far, non-terrain and between-anchor
failure counts are zero. The largest discarded normal displacement is
1.3546716 m, versus at most 0.0019107027 m tangent rounding. The full
composite-centre reconstruction exceeds 1 mm on 88221 shimmer pixels.

| Pass diagnostic | Crawl % | Shimmer % |
|---|---:|---:|
| Linear albedo | 2.8019 | 0.7757 |
| Mapped normal | 2.8439 | 0.7934 |
| Direct HDR, clamped | 2.8363 | 0.7956 |
| Indirect HDR, clamped | 2.0626 | 0.4563 |
| Full look without SSAO | 2.8419 | 0.7957 |
| Sun shadow | 0 | 0 |

The first four and shadow pass quantize diagnostic RGB to bytes, with
normals mapped from [-1,1] and HDR clamped to [0,1]. Full no-SSAO uses the
normal display transform. These are different contrasts, not additive
contributions. The shadow field is constant on this path. Removing SSAO
still misses the original target; neither SSAO nor shadowing alone explains
the failure.

Exact primary keys contain two global integer texel coordinates plus the
projection axis, sign and whole mip. Each f32 is transported as four
byte-valued half channels, preserving its bits instead of matching rounded
half-precision positions. Position, geometric and mapped normals, all ten
weights, macro variation, far fade, albedo, direct/indirect light, raster
source and resolved source triangle, and lookup status are read separately.
For a key present in the previous image, attribute comparisons choose the
closest shaded centre among those exact-key matches. Position tolerance
is 0.1 mm; other attribute tolerances are 0.00001. This tests reproduction
of attributes, without assuming that a matching key proves visibility or
that every pixel with that key has identical attributes.

| Correlation on full-look failures | Crawl pixels | Shimmer pixels |
|---|---:|---:|
| Total | 295104 | 107608 |
| Lookup encountered a patch crossing | 406 | 222 |
| Final triangle containment failed | 404 | 220 |
| Offset projection/half-quantization error >1 mm | 173237 | 88213 |
| Full composite-centre reconstruction error >1 mm | 173245 | 88221 |
| Also shimmers without SSAO | 75321 | 75230 |
| No exact primary key anywhere in previous frame | 45473 | 44576 |
| No exact primary key among metric's four previous samples | 76871 | 75447 |
| Nearest previous sample has a different primary key | 269340 | 90969 |
| Matching-key position changed >0.1 mm | 422 | 219 |
| Matching-key geometric normal changed | 434 | 223 |
| Matching-key weights 0/1/2 changed | 1 | 1 |
| Matching-key weights 3/4/5 changed | 91 | 58 |
| Matching-key weights 6/7/8 changed | 0 | 0 |
| Matching-key weight 9 / macro variation / far fade changed | 409 | 210 |
| Matching-key albedo changed | 331 | 194 |
| Matching-key mapped normal changed | 434 | 223 |
| Matching-key direct light changed | 422 | 219 |
| Matching-key indirect light changed | 311 | 173 |
| Matching-key raster source triangle changed | 17354 | 7054 |
| Matching-key lookup status changed | 650 | 323 |
| Matching-key resolved source triangle changed | 4097 | 1896 |
| Matching-key sun-shadow factor changed | 0 | 0 |

The offset error is the difference between the shaded offset and the
two half-precision tangent components the composite can carry; its maximum
on failing pixels is 1.354672 m. A second check reconstructs the complete
composite centre from the recorded projection ray, R32 view distance and
the two half-quantized tangent offsets, then compares it with the exact
shaded point. Its maximum error is 1.354669 m. Large centre inconsistencies
deserve investigation, but the no-SSAO result already fails. Lookup misses
and changed attributes are a small subset of the full-look shimmer. These
correlations do not establish terrain attribute lookup as the cause of the
street missing its target, or promise that repairing it would pass. The
missing keys among the metric's four samples support investigating primary
texel visibility/minification next; this is an inference, not a completed
causal knockout or permission to alter the metric.

Under the owner's condition, stop here rather than change reconstruction
on inconclusive attribution. No stabilization, SPEC rewrite, golden update
or acceptance pass is claimed in this round. Production retains only the
previous attachment correction; all prototype bindings and diagnostic APIs
are restored out after the experiment. Quiet timing, complete workspace
validation and performance acceptance remains pending.

### Round 2: attachment contract and residual isolation

Round 2 corrects the terrain/composite attachment contract (SPEC 7.6 step 6).
Terrain previously wrote XYZ normal and distance; the consumer reads an
octahedral normal in XY and surface-axis texel offsets in ZW. It now uses
the world shader encoding, including half rounding before axis selection.
A rendered flat-terrain regression fails before this correction (unsnapped
W contains half bits 22845 rather than zero), and passes after it. It also
checks the oct normal and bounded, nonzero mip-zero snapping offsets.

The correction alone does **not** stabilize the street. Comparable 120-frame
probes (crawl / shimmer percentages, zero crawl between re-anchors):

| View | Original | Corrected attachment |
|---|---:|---:|
| Valley | 2.4385 / 0.3970 | 2.3491 / 0.3080 |
| Ridge | 2.3046 / 0.5465 | 2.2989 / 0.5427 |
| Street | 2.9209 / 0.8997 | 3.1719 / 1.2197 |

Diagnostic knockouts on the same street, all with SSAO disabled:

| Diagnostic | Crawl % | Shimmer % |
|---|---:|---:|
| Full terrain material and lighting | 2.9100 | 0.8906 |
| Unlit albedo, including height blend and macro tint | 2.8541 | 0.8155 |
| Uniform albedo 0.4, roughness 0.8, AO 1, geometric shading normal | 1.2679 | 0.3005 |
| Weights 0..2 as RGB, unlit | 0.8441 | 0.0932 |
| Sun shadows removed | 2.9100 | 0.8906 |

These are isolation experiments, not acceptance: removing sun shadows
changes no pixel counts, while both material response and lighting contain
residual instability. SSAO adds instability after the contract correction.
Logs are under `target/terrain-contract-diagnostics`; full material and
lighting are restored after each sweep. No new architectural conclusion
follows from the albedo hypothesis alone.

Field-only diagnostics (same path, unlit and without SSAO) measure
1.0398 / 0.2143% for the reconstructed normal mapped to RGB,
0.0003 / 0.0002% for the primary texel phase, and 0.0985 / 0.0010%
for the selected mip/projection encoded as RGB. Thus primary sampling
coordinates are effectively fixed at the centre, and changes in mip or
projection are a small contribution. The carried normal is less stable
than that grid. These debug colours have different contrast and must not
be added to, or directly subtracted from, the full-colour metric.
Logs: `target/terrain-contract-fields`.

Using the actual triangle normal for the attachment, rather than the
interpolated shading normal, measures 2.9412 / 0.9428% on the full-look
street. With that plane normal and full wide-map mip chains, the next
sweep (extra wide-map bias over 4–30 m, shading grid still capped at 4 m)
measures:

| Extra bias | Street crawl % | Street shimmer % |
|---:|---:|---:|
| 0 | 2.7994 | 0.7741 |
| 1 | 2.6892 | 0.6849 |
| 2 | 2.6150 | 0.6277 |
| 4 | 2.5152 | 0.5417 |
| 8 | 2.5155 | 0.5420 |

These are full-look diagnostics, including SSAO, not a passing after.
The result saturates by +4 and still misses both targets. Every trial has
zero between-anchor crawl. Logs: `target/terrain-contract-mips`. The
plane-normal probe and all mip changes were reverted after measurement;
the retained renderer change is the shared attachment-format correction.

A direct identity probe wrote the reconstructed primary centre's XZ and
half-rounded oct normal into the attachment, then matched centre half words
across re-anchors on the same street. Restricting distances to 30–200 m,
10,820 of 19,706 matching centres had different normal encodings. Terrain
is single-valued in XZ; in this mostly horizontal view the primary projection
is Y. Half-word position matching limits precision, so this is diagnostic
evidence, not a new acceptance metric. It directly demonstrates differing
carried normals at matching primary centres, beyond the colour-only probes.
Log: `target/terrain-identity-probe.txt`. The temporary raw-readback API,
injected attachment and identity test were removed after measurement.

The next recommended design is to evaluate carried attributes in the
triangle containing the primary texel centre, rather than extrapolating the
pixel triangle outside its bounds. This keeps a deterministic spatial field
and needs no colour history. It changes SPEC 7.11's derivative-based
attribute reconstruction, so it requires approval before implementation.
No such design change is included here.

Two final material knockouts isolate the remaining albedo terms: removing
height blending from the unlit albedo gives 2.8537 / 0.8153%, almost the
same as 2.8541 / 0.8155% with it; a uniform albedo with only macro tint
gives 0.3077 / 0.0672%. Height blending is therefore a small contribution
on this path. Logs: `target/terrain-no-height-albedo.txt` and
`target/terrain-macro-only.txt`.

The round-1 averaged-material bound was also repeated with the corrected
attachment and actual triangle-plane normal: wide maps forced to their
fully averaged level, fading over 4–30 m, full lighting and SSAO. It still
fails at 2.4772 / 0.5096%. The earlier fade is a diagnostic change to the
specified 30–150 m range, not an authorized production mitigation. This
closes the remaining comparison with the original mismatch present; all
these changes were reverted. Log: `target/terrain-average-corrected.txt`.

The corrected full acceptance paths retain all original camera settings,
resolution, view distance, near-band guards and metrics:

| View | Before crawl / shimmer % | Corrected crawl / shimmer % | Corrected near / far shimmer % |
|---|---:|---:|---:|
| Valley, 600 slow + 300 medium | 0.950 / 0.170 | 0.927 / 0.148 | 0.139 / 5.918 |
| Ridge, same turns | 0.900 / 0.183 | 0.899 / 0.183 | 0.147 / 0.195 |
| Street, 120 medium | 2.921 / 0.900 | 3.172 / 1.220 | 1.220 / no far pixels |

Between-anchor crawl is zero throughout. Valley near shimmer improves to
100246 / 71938626; ridge near shimmer is 15748 / 10691078, exceeding its
pinned 15457 / 10691078 baseline. The ridge near guard and both street
overall limits fail; none of those limits has been relaxed. Report:
`target/terrain-walk/report.txt`.

Inspected near-ground before/after pairs: `target/terrain-before/scree.png`
and `target/terrain-contract-scree.png`; `target/terrain-before/ridge.png`
and `target/terrain-contract-ridge.png`. Material detail is preserved;
the attachment repair introduces no mip softening. Refreshed and inspected
goldens (under `games/demo/tests/golden`):

* `terrain-beach.png`, `terrain-beach-sea.png`, `terrain-valley.png`,
  `terrain-valley-dusk.png`, `terrain-cliff.png`, `terrain-overview.png`:
  correct the composite's terrain point and normal for fog and occlusion.
* `foliage-near.png`, `foliage-mid.png`, `foliage-impostor.png`: the same
  repair in the ground behind and beneath foliage; foliage code is unchanged.
* `exact-water-sea.png`, `exact-water-river.png`,
  `exact-water-river-flow.png`: the opaque terrain attachment consumed by the
  composite and water's bottom-plane reconstruction now follows the contract.
* `island-0000.png`, `island-0240.png`, `island-0420.png`,
  `island-0540.png`, `island-0780.png`: the same terrain attachment repair
  in the dry and shallow-water island walk; simulation dumps still match.

The pinned island replay dump still matches exactly. The final loaded
timing report is software median 47.32 ms / worst 78.75 ms; RTX median
0.14 / worst 0.18 ms. Loads included 32.87 / 42.18 / 38.84 and
13.80 / 28.89 / 34.28. Neither the 1 ms delta nor island budgets have quiet
evidence; the loaded baseline is unsuitable for that comparison.

The 2026-11-13 unchanged-renderer baseline on llvmpipe LLVM 23.1.4:

| View | Crawl % | Shimmer % | Near shimmer % | Far shimmer % |
|---|---:|---:|---:|---:|
| Valley, 600 slow + 300 medium frames | 0.950 | 0.170 | 0.161 | 5.911 |
| Ridge, same turns | 0.900 | 0.183 | 0.145 | 0.196 |
| Haven street, 120 medium frames | 2.921 | 0.900 | 0.900 | no far pixels |

All three have zero crawl between re-anchors. Near and far split at 1 km.
The ridge differs from the historical 1.507 / 0.933 measurement; the near
band still reproduces it. Haven uses the generated town centre (-496, 208),
eye height 1.62 m, pitch -4 degrees and yaw -10 through 37.6 degrees
(0.4 degrees per frame); this is bare settlement terrain, without buildings.

A +2 bias transitioning from 1 to 2 km leaves every count unchanged:
the near-map mip cap (9) limits the wide maps to level 5. Letting wide maps
use their full chain, while keeping the shading grid at most 4 m across,
gives these 120-frame medium-turn probes. Bias transitions over 30 to 150 m:

| Extra bias | Valley crawl / shimmer % | Ridge crawl / shimmer % | Street crawl / shimmer % |
|---:|---:|---:|---:|
| 0 | 2.4379 / 0.3960 | 2.0430 / 0.3790 | 2.7766 / 0.7352 |
| 0.5 | 2.4301 / 0.3972 | 2.0299 / 0.3691 | 2.6817 / 0.6456 |
| 1 | 2.4220 / 0.3982 | 2.0104 / 0.3585 | 2.6713 / 0.6503 |
| 2 | 2.4222 / 0.4077 | 2.0104 / 0.3585 | 2.5985 / 0.5955 |
| 4 | 2.4167 / 0.4144 | 2.0104 / 0.3585 | 2.5009 / 0.5115 |

These probes are experiments, not passing acceptance evidence. Every probe
has zero crawl between re-anchors. At +4 the street's distant ground already
looks noticeably softer. Baseline scree and ridge shots were inspected and
are retained under `target/terrain-before`; reports are in
`target/terrain-before/report.txt` and `target/terrain-sweep`.

Moving the extra bias transition to 4–30 m (nearest 4 m unchanged) still
misses the street targets:

| Extra bias | Valley crawl / shimmer % | Ridge crawl / shimmer % | Street crawl / shimmer % |
|---:|---:|---:|---:|
| 0.5 | 2.2826 / 0.3675 | 2.0285 / 0.3689 | 2.6379 / 0.6093 |
| 1 | 2.2292 / 0.3741 | 2.0073 / 0.3575 | 2.5889 / 0.5980 |
| 2 | 2.1594 / 0.3620 | 2.0053 / 0.3572 | 2.4760 / 0.5269 |
| 4 | 2.0858 / 0.3450 | 2.0018 / 0.3561 | 2.3286 / 0.4273 |

Reports: `target/terrain-sweep-close`. Zero crawl between re-anchors on
every probe. These are 120-frame paths and should not be compared directly
with the combined 900-frame valley/ridge acceptance paths.

Two further probes also miss:

| Trial | Valley crawl / shimmer % | Ridge crawl / shimmer % | Street crawl / shimmer % |
|---|---:|---:|---:|
| Bias +4 over 4–30 m, shading snap follows full mip (up to 64 m) | 2.4220 / 0.5286 | 2.0022 / 0.3570 | 2.3693 / 0.5830 |
| Fully averaged wide material, blending over 4–30 m, shading snap capped at 4 m | 2.2087 / 0.3427 | 2.0095 / 0.3574 | 2.4496 / 0.4715 |

Neither trial crawls between re-anchors. Round 1 restored production shading.
Round 2 retains the attachment correction described above. A mip choice that is
already a function of a fixed eye and surface does not switch while turning,
so distance-mip hysteresis alone cannot change these re-anchor results.
The averaged-material result suggests terrain attribute reconstruction and
lighting contribute to the residual, but does not isolate each contribution.
Investigating a world-grid shading cache would change SPEC 7.11; retaining
re-anchor colour history would add render state to SPEC 8.8. Round 1 requested
that decision prematurely; the revised work first isolates the remaining
contributions. Quiet timing evidence (round 1 load reached
68.64 / 54.76 / 37.30) remains outstanding. Round 1 changed no goldens;
round 2 updates the references listed above.

Baseline timing under load: software median 35.02 ms, worst 54.95 ms;
RTX 4080 median 0.17 ms, worst 0.37 ms. Load averages during the run ranged
from 12.71 / 21.85 / 24.96 to 40.04 / 23.92 / 25.79. These are not quiet
timing evidence and cannot establish the 1 ms regression guard.

`crates/oxel-terrain` turns a recipe (a small RON file) and its seed into a world: a global height grid with its drainage, lakes, sea, climate, biomes, settlement platforms and routed roads, then fine samples per 64 m chunk for rendering and physics. Generation is deterministic: f64 arithmetic with transcendentals through `libm`, no hash maps, seeded noise and PCG32 streams, and threads that each write their own rows, so the output is bit-identical across runs, machines and thread counts.

![Shaded relief of the demo island](terrain/relief.png)


## Performance disposition (2026-11-15)

The lavapipe +1 ms delta limit is waived for this attachment correctness
fix only. The failed confirmation deltas (+1.13 / +1.14 / +0.48 ms) and
earlier valid +1.75 ms failure remain evidence, with no exclusions or
changed statistics. Full-look cost attribution on lavapipe remains
unresolved; the loaded comparisons do not establish unavoidable cost.
RTX passes all three quiet pairs (+0.04 / +0.03 / +0.05 ms); its paired
SSAO knockout supports a corrected-data SSAO cost. SPEC 2's software
budget is unchanged; WP-0061 owns meeting it with the corrected renderer.
The rule and failures below record the protocol before this exception.

## Confirmation rule

Three fresh alternating baseline/after pairs on both original adapters, every pair at most +1 ms, with fresh passing preflights in a reserved quiet window. Keep all results; stop on contention. If all pass, the earlier +1.75 ms pair remains an unexplained pre-confirmation result; if any fails, criterion 4 fails. Confirmation ran on 2026-11-15 and failed; see below.


## Confirmation results (2026-11-15)

Three alternating pairs with the unchanged prepared executables and pooled
nine-shot metric. Every pair must be at most +1 ms on both adapters.

| Pair | Lavapipe baseline / after / delta ms | RTX baseline / after / delta ms |
|---|---|---|
| 1 | 31.72 / 32.85 / +1.13 | 1.36 / 1.40 / +0.04 |
| 2 | 31.41 / 32.55 / +1.14 | 1.36 / 1.39 / +0.03 |
| 3 | 31.91 / 32.39 / +0.48 | 1.35 / 1.40 / +0.05 |

FAIL: pairs 1 and 2 exceed the software limit. All six preflights pass.
The historical +1.75 ms failure remains unexplained and retained; this
failed confirmation does not permit excluding it. No result was retried
or discarded. Six passing measurement tests do not imply gate acceptance.

Lavapipe world stage-mean deltas: +0.475 / +0.256 / +0.666 ms;
composite: +0.379 / +0.387 / +0.378 ms. These are attribution leads,
not additive components of pooled median deltas. Per-shot attribution
cannot be recovered from this unchanged aggregate harness.

Checked prepared executable/harness hashes match the original records:

```
baseline: 0465334a6568894f091b54a96a430234b2da1c720ed51d1a55211d47385ce668
after: 9ba716924b5caefd9ad6761227e2caace9752ba8162eb77f8aafa1765193a6a9
harness_sha256: bf3bb59d51524b5d35e4a60965796ed078c0402ef80a789d56f8ea75df481587
```

### Run 1: baseline

```text
load (1/5/15): (0.3759765625, 2.16650390625, 4.94775390625); fresh CPU busy: 0.31%; CPUs: 32
running 1 test
stage means: shadows 0.038 ms, world 31.970 ms, composite 2.034 ms
times llvmpipe (LLVM 23.1.4, 256 bits), view 6000 m: gpu median 31.72 ms, worst 53.49 ms; cpu prepare+encode median 0.47 ms; first frame (all patches built) cpu median 53.7 ms, worst 67.2 ms
stage means: shadows 0.001 ms, world 1.139 ms, composite 0.227 ms
times NVIDIA GeForce RTX 4080, view 12000 m: gpu median 1.36 ms, worst 2.01 ms; cpu prepare+encode median 0.36 ms; first frame (all patches built) cpu median 49.1 ms, worst 58.0 ms
test timing_report ... ok

test result: ok. 1 passed; 0 failed; 0 ignored; 0 measured; 6 filtered out; finished in 53.79s
```

### Run 2: after

```text
load (1/5/15): (0.69873046875, 1.93505859375, 4.6923828125); fresh CPU busy: 0.25%; CPUs: 32
running 1 test
stage means: shadows 0.037 ms, world 32.445 ms, composite 2.413 ms
times llvmpipe (LLVM 23.1.4, 256 bits), view 6000 m: gpu median 32.85 ms, worst 53.50 ms; cpu prepare+encode median 0.47 ms; first frame (all patches built) cpu median 52.9 ms, worst 66.9 ms
stage means: shadows 0.001 ms, world 1.140 ms, composite 0.270 ms
times NVIDIA GeForce RTX 4080, view 12000 m: gpu median 1.40 ms, worst 2.08 ms; cpu prepare+encode median 0.36 ms; first frame (all patches built) cpu median 49.4 ms, worst 62.3 ms
test timing_report ... ok

test result: ok. 1 passed; 0 failed; 0 ignored; 0 measured; 9 filtered out; finished in 53.91s
```

### Run 3: baseline

```text
load (1/5/15): (1.59521484375, 2.0224609375, 4.55126953125); fresh CPU busy: 0.28%; CPUs: 32
running 1 test
stage means: shadows 0.038 ms, world 32.238 ms, composite 2.043 ms
times llvmpipe (LLVM 23.1.4, 256 bits), view 6000 m: gpu median 31.41 ms, worst 52.59 ms; cpu prepare+encode median 0.47 ms; first frame (all patches built) cpu median 52.9 ms, worst 68.0 ms
stage means: shadows 0.001 ms, world 1.131 ms, composite 0.225 ms
times NVIDIA GeForce RTX 4080, view 12000 m: gpu median 1.36 ms, worst 2.02 ms; cpu prepare+encode median 0.35 ms; first frame (all patches built) cpu median 48.7 ms, worst 59.0 ms
test timing_report ... ok

test result: ok. 1 passed; 0 failed; 0 ignored; 0 measured; 6 filtered out; finished in 53.85s
```

### Run 4: after

```text
load (1/5/15): (2.044921875, 2.15966796875, 4.4443359375); fresh CPU busy: 0.31%; CPUs: 32
running 1 test
stage means: shadows 0.038 ms, world 32.494 ms, composite 2.430 ms
times llvmpipe (LLVM 23.1.4, 256 bits), view 6000 m: gpu median 32.55 ms, worst 55.27 ms; cpu prepare+encode median 0.45 ms; first frame (all patches built) cpu median 54.0 ms, worst 68.4 ms
stage means: shadows 0.001 ms, world 1.147 ms, composite 0.271 ms
times NVIDIA GeForce RTX 4080, view 12000 m: gpu median 1.39 ms, worst 2.77 ms; cpu prepare+encode median 0.36 ms; first frame (all patches built) cpu median 48.9 ms, worst 57.8 ms
test timing_report ... ok

test result: ok. 1 passed; 0 failed; 0 ignored; 0 measured; 9 filtered out; finished in 54.04s
```

### Run 5: baseline

```text
load (1/5/15): (1.40283203125, 1.94580078125, 4.2138671875); fresh CPU busy: 0.47%; CPUs: 32
running 1 test
stage means: shadows 0.038 ms, world 31.953 ms, composite 2.047 ms
times llvmpipe (LLVM 23.1.4, 256 bits), view 6000 m: gpu median 31.91 ms, worst 51.31 ms; cpu prepare+encode median 0.47 ms; first frame (all patches built) cpu median 52.5 ms, worst 68.2 ms
stage means: shadows 0.001 ms, world 1.135 ms, composite 0.227 ms
times NVIDIA GeForce RTX 4080, view 12000 m: gpu median 1.35 ms, worst 2.00 ms; cpu prepare+encode median 0.36 ms; first frame (all patches built) cpu median 48.6 ms, worst 57.9 ms
test timing_report ... ok

test result: ok. 1 passed; 0 failed; 0 ignored; 0 measured; 6 filtered out; finished in 53.80s
```

### Run 6: after

```text
load (1/5/15): (2.12890625, 2.10888671875, 4.14111328125); fresh CPU busy: 0.22%; CPUs: 32
running 1 test
stage means: shadows 0.038 ms, world 32.619 ms, composite 2.425 ms
times llvmpipe (LLVM 23.1.4, 256 bits), view 6000 m: gpu median 32.39 ms, worst 56.50 ms; cpu prepare+encode median 0.47 ms; first frame (all patches built) cpu median 52.9 ms, worst 68.1 ms
stage means: shadows 0.001 ms, world 1.147 ms, composite 0.270 ms
times NVIDIA GeForce RTX 4080, view 12000 m: gpu median 1.40 ms, worst 2.11 ms; cpu prepare+encode median 0.36 ms; first frame (all patches built) cpu median 50.4 ms, worst 56.9 ms
test timing_report ... ok

test result: ok. 1 passed; 0 failed; 0 ignored; 0 measured; 9 filtered out; finished in 53.92s
```
