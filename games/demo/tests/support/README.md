# Terrain experiment archive

[Contract-cost attribution](attribution.md) retains compact per-shot/pass
results, median sample identities and hashes from the full-look/SSAO-off
comparisons and rejected fixed-index candidate. Raw records and binaries
remain local under `target/wp71-attribution26`. `make terrain-attribution`
runs the current producer with the same detailed harness, full look then
SSAO off; its loaded results never establish acceptance.

The production change is the terrain attachment correction. Historical
lookup and street diagnostics are patches against `df276b46ab`; neither
patch is applied to the live checkout. [REPORT.md](REPORT.md) records the
functional results, original timing pairs, preflights, executable/harness
hashes, cost breakdown and filtering/diagnosis evidence. Raw logs and
whole-file backups are local under `target/wp71-round21-evidence` and
are intentionally excluded from the committed archive.

To reproduce the historical street diagnosis from the repository root:

```sh
mkdir -p target/street-archive
git archive df276b46ab | tar -x -C target/street-archive
git -C target/street-archive apply ../../games/demo/tests/support/street-diagnosis-from-df276b46ab.patch
make -C target/street-archive build CARGO_BUILD_JOBS=8
cargo test --manifest-path target/street-archive/Cargo.toml --release -p oxel-demo --test terrain street_correlated_diagnosis -- --ignored --nocapture
```

The fixture reproduces 295104 crawl / 107608 shimmer pixels on the
historical lookup, not the current production renderer. It reports the
discarded normal offset separately from tangent rounding. Use a fresh
export directory; no current master source hash is required. The archive
patch was applied to a clean export and all seven output files matched
the original diagnostic bytes exactly. This does not claim a new render
of unchanged experimental inputs.

WP-0091's rejected containing-triangle implementation is
[from-df276b46ab.patch](wp71-lookup-experiment/from-df276b46ab.patch).
To inspect or reproduce it, export the same commit into a different
empty directory and apply that patch instead; `cargo test --release -p
oxel-demo --test terrain timing_report -- --ignored --nocapture` runs
its nine-shot timing harness from that export. Do not combine the two
patches. Timing acceptance requires a reserved quiet window; archived
lookup timings fail the +1 ms gate and are separate from contract-only
confirmation.

Only four near-ground PNGs remain, each linked from docs/terrain.md.
Production validation commands remain in the WP Try it section; the
historical source-swapping runner and Make target were removed.
