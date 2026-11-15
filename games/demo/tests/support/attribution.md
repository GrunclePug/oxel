# Contract-only attribution, 2026-11-15

Loaded diagnostics only; no acceptance result. Nine unchanged shots, one warm-up and twenty measured frames per shot. Records emitted after sampling. Upper pooled median matches the acceptance calculation. All raw frame records and build logs are local in target/wp71-attribution26.

| Adapter / mode | Old median ms | Correct median ms | Delta ms | Shadow / world / composite mean deltas ms |
|---|---:|---:|---:|---|
| software / full | 45.500 | 34.384 | -11.117 | -0.114 / -39.612 / -6.847 |
| software / off | 31.330 | 31.747 | +0.417 | +0.001 / +0.158 / -0.006 |
| RTX / full | 1.361 | 1.402 | +0.041 | +0.000 / +0.098 / +0.048 |
| RTX / off | 1.142 | 1.209 | +0.068 | +0.000 / +0.150 / +0.008 |

## software full-look shot attribution

| Shot | Old / correct median ms | World mean delta ms | Composite mean delta ms |
|---|---:|---:|---:|
| beach | 43.716 / 45.751 | +3.221 | +1.503 |
| beach-sea | 64.243 / 55.839 | -7.765 | -0.296 |
| valley | 52.083 / 40.519 | -11.164 | -0.370 |
| ridge | 224.744 / 45.826 | -179.400 | -32.247 |
| valley-dusk | 176.192 / 33.437 | -132.296 | -24.709 |
| ridge-dusk | 43.217 / 31.352 | -13.771 | -1.957 |
| scree | 43.272 / 33.158 | -8.376 | -1.499 |
| cliff | 32.671 / 25.412 | -5.910 | -1.892 |
| overview | 32.983 / 31.578 | -1.049 | -0.157 |

old-full pooled ranks 89–91 (zero-based): scree frame 0 45.281154ms; ridge-dusk frame 5 45.500420ms; scree frame 19 45.723373ms.

correct-full pooled ranks 89–91 (zero-based): valley-dusk frame 14 34.334414ms; overview frame 18 34.383708ms; scree frame 1 34.566375ms.

old-off pooled ranks 89–91 (zero-based): scree frame 17 31.275893ms; scree frame 19 31.330055ms; valley-dusk frame 4 31.547257ms.

correct-off pooled ranks 89–91 (zero-based): valley-dusk frame 3 31.721680ms; valley-dusk frame 5 31.747208ms; valley-dusk frame 18 31.853059ms.

## RTX full-look shot attribution

| Shot | Old / correct median ms | World mean delta ms | Composite mean delta ms |
|---|---:|---:|---:|
| beach | 0.128 / 0.138 | +0.001 | +0.008 |
| beach-sea | 0.827 / 1.048 | +0.162 | +0.063 |
| valley | 1.936 / 2.040 | +0.028 | +0.075 |
| ridge | 1.927 / 2.036 | +0.441 | +0.074 |
| valley-dusk | 1.664 / 1.797 | +0.113 | +0.123 |
| ridge-dusk | 1.345 / 1.397 | +0.062 | +0.038 |
| scree | 1.747 / 1.791 | +0.060 | +0.037 |
| cliff | 1.346 / 1.374 | +0.010 | +0.016 |
| overview | 1.336 / 1.348 | +0.008 | +0.001 |

old-full pooled ranks 89–91 (zero-based): cliff frame 2 1.358848ms; ridge-dusk frame 11 1.360896ms; overview frame 7 1.360896ms.

correct-full pooled ranks 89–91 (zero-based): cliff frame 19 1.397760ms; ridge-dusk frame 5 1.401856ms; ridge-dusk frame 10 1.401856ms.

old-off pooled ranks 89–91 (zero-based): overview frame 13 1.141760ms; overview frame 15 1.141760ms; overview frame 10 1.142784ms.

correct-off pooled ranks 89–91 (zero-based): ridge-dusk frame 12 1.206272ms; ridge-dusk frame 9 1.209344ms; ridge-dusk frame 16 1.209344ms.

## Diagnostic executable hashes

old: `6f4a542a9afd130d76943a03a10738cb392443595c790bfeea8289a9a0726c9d`
correct: `57598e523093eb0c1afba671004cd6e00c92e06cd9ce08cfa1fd477febd51318`
candidate: `4f85371acc96836fef4f55ff9abf1173ce89ed6d7f21be1ffd380b0298939d56`

## SSAO-off per-shot attribution

| Adapter / shot | Old / correct median ms | World mean delta ms | Composite mean delta ms |
|---|---:|---:|---:|
| software / beach | 39.047 / 38.272 | -0.792 | -0.087 |
| software / beach-sea | 50.581 / 51.033 | +0.845 | -0.007 |
| software / valley | 36.504 / 35.825 | -0.458 | -0.078 |
| software / ridge | 41.925 / 41.189 | -0.498 | -0.046 |
| software / valley-dusk | 31.019 / 31.345 | +0.347 | +0.030 |
| software / ridge-dusk | 28.895 / 29.662 | +0.656 | -0.004 |
| software / scree | 30.705 / 31.200 | +0.400 | +0.036 |
| software / cliff | 23.453 / 23.820 | +0.258 | +0.062 |
| software / overview | 27.933 / 28.855 | +0.664 | +0.038 |
| RTX / beach | 0.118 / 0.119 | +0.000 | +0.000 |
| RTX / beach-sea | 0.135 / 0.617 | +0.450 | +0.030 |
| RTX / valley | 0.896 / 1.791 | +0.857 | +0.047 |
| RTX / ridge | 1.774 / 1.790 | +0.019 | -0.001 |
| RTX / valley-dusk | 1.518 / 1.534 | -0.032 | -0.000 |
| RTX / ridge-dusk | 1.210 / 1.209 | +0.010 | -0.000 |
| RTX / scree | 1.546 / 1.566 | +0.021 | +0.000 |
| RTX / cliff | 1.111 / 1.121 | +0.008 | -0.000 |
| RTX / overview | 1.142 / 1.152 | +0.013 | +0.000 |

## Rejected fixed-index SSAO candidate

The unchanged tap formulas were moved to a helper and called sixteen times with literal indices, exposing the fixed directions and reaches to constant folding. No tap, radius, attachment or half-rounded producer axis changed. This was a cost probe, not a validated replacement. Production composite is restored byte-for-byte.

| Adapter | Candidate / adjacent control median ms | Delta ms | World / composite mean delta ms |
|---|---:|---:|---|
| software | 48.309 / 36.028 | +12.281 | +29.915 / +6.547 |
| RTX | 1.612 / 1.394 | +0.218 | +0.244 / +0.010 |

## Interpretation and boundary

RTX supports an SSAO consumer contribution: composite mean delta is +0.048 ms with SSAO, +0.008 ms without it. The remaining world mean delta is +0.098 / +0.150 ms; these loaded samples are consistent with producer cost independently of SSAO, but do not isolate individual instructions or exclude run variation. On software with SSAO off, world mean rises +0.158 ms and composite falls 0.006 ms; the pooled median rises +0.417 ms. Full-look software old/correct is strongly confounded: ridge and valley-dusk old medians reach 224.744 / 176.192 ms while corrected medians are 45.826 / 33.437 ms. No causal software SSAO delta or explanation of historical quiet failures can be inferred by subtracting those loaded runs.

The recorded ranks identify the actual median shots and frames; pass means are not added to explain median changes. The fixed-index candidate demonstrates no improvement and is rejected. No production optimization remains. This bounded round ends without claiming the contract cost unavoidable or exhausting other implementations. Reliable software full-look attribution would need a separate quiet diagnostic interval. The 2026-11-15 exception subsequently waived the software delta limit for this correctness fix; further attribution was not performed. The failed software confirmation measurements remain recorded; RTX passes, and no fresh acceptance sequence was run.

Retained harness: make terrain-attribution runs full look then SSAO-off serially for the current producer. It prints 180 samples per adapter per mode after sampling; each sample names shot, frame and the three GPU stages. Production times and timing_report functions remain unchanged. Diagnostic test builds replaced the shared test executable, so the old prepared after-executable hash is invalidated and must be rebuilt/rechecked before any future acceptance interval. Existing round-9 functional and round-20 verification evidence remains historical and applies to unchanged production shaders, not a new performance pass.

## Raw record digests

All six measurement tests completed with 1 passed and 0 failed. Raw logs stay outside the committed archive.

old-full: `375cb6551ee747172a9582f5930c3cbca7d5ef7873bf37ea2a506a886ed9757a`

correct-full: `1339418f33f44bf84ae59a40acf3192136b018bd91f52d38255d1f34dd893897`

old-off: `b367f30915264525b519823bcfe89a06368056a0f5461cf1fa0d3027fb3cfead`

correct-off: `ffdadfc310682c5402e8eb443035c17c436603253940520bf4a25b5aa8358281`

candidate-full: `996fe8b2c54e97f51e1eff9836bce2b3d054a1dd89681973556c5d6e902da774`

control-full: `b9a81cdd46081b6b0c795dc5983071a548687ac6ac4ec5d14361021b8b563657`

Production source hashes after restoring probes:

terrain.wgsl: `f97d24a852a00f59be472f4d6c23fe8b5d35cdba7be1c396fd1c20448a61919b`

composite.wgsl: `808934d5ef2552910e61e726ca4c3a941bdbee74da54e063745f164b35577b50`
