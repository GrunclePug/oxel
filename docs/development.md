# Development

Run Make from the repository root. Use stable Rust with rustfmt and Clippy. The engine's graphical tests use Mesa lavapipe even on a machine with a discrete GPU.

Install [cargo-nextest](https://nexte.st/docs/installation/pre-built-binaries/) for tests and `cargo-audit` for dependency checks. Both are available as Arch packages. To build them from source, run `cargo install --locked cargo-nextest cargo-audit`.

## Checks

| Command | Scope |
| --- | --- |
| `make ci` | Formatting, lint, isolated features, routine tests, render checks and dependency audit |
| `make ci-full` | The same checks with the full suite |
| `make modules` | Dependency boundaries for each consumer |
| `make test-demo` | Demo simulation, saved games and script validation without a client |
| `make test-modules` | Dependency boundaries, isolated feature combinations and `make test-demo` |
| `make test` | Engine tests and doctests, saves, exact replays and `make test-demo` |
| `make test-render` | Compare the boxes scene to its golden and a resumed renderer to a continuous run |
| `make test-full` | Module checks, every unignored engine and demo test and all doctests |
| `make test-sim` | The simulation crates and the lab, built with optimization. Takes the fastest graphics driver it finds and needs one |
| `make test-sim-doc` | The doctests of the simulation crates |
| `make test-sim-full` | Both, with the tests that drive for minutes |
| `make example-inventory` | A container and its stack limits |
| `make example-terrain` | A seeded world with no window or GPU |
| `make example-tiles` | A small 2D world in a window, or offscreen with `ARGS` |

Use `make test` during development. It enables the engine features normally selected by the demo and tests the demo simulation without its client. The app and renderer still use lavapipe for short offscreen tests. Run `make test-modules` when changing crate boundaries or optional features. It also checks water saves and replays without the app's default features. CI runs these checks on every push to master and every pull request.

Both suites use nextest with its default parallelism and no retries. `make test-sim` retries only the tests that measure real milliseconds. CI overlaps independent checks, so a test run can start while Cargo builds another feature set. They share engine test binaries and select different tests at runtime. Cargo runs the doctests for each feature set. The three manual timing targets (`flight`, `foliage` and `island_profile`) use `test = false` so Cargo only links them when requested. The lint target names those three explicitly so Clippy still checks them.

Run `make ci-full` before releases and for changes to rendering, previews, terrain, character grounding, saves or replays. It adds the remaining client tests, image comparisons, a rejected stair contact and a 12-tick demo smoke test. The smoke test saves mid-stride, resumes in a fresh process and compares the final state and rendered frame with an uninterrupted run.

The simulation crates and the lab have a suite of their own, because they need optimization and take much longer to build. CI splits it over four machines. A test marked `#[ignore = "known failure: ..."]` names a gap in the simulation. Remove the mark when you close the gap.

A change that should not alter the simulation can be checked against an older build with `python3 tools/lab/compare.py OLD NEW`, which plays all recorded drives on both and compares every tick.

Test each behavior in the crate that owns it. Use a small scene or a saved state just before a regression. Add an integration test when the failure depends on how crates work together. Keep [longer playthroughs](demo.md#replay) and performance measurements available for manual runs.

To run `make ci-full` on GitHub, choose **Actions → CI → Run workflow**.

For a replay failure, compare state dumps byte for byte first. For a rendering difference, inspect the PNGs in `target/oxel-test-out/` and compare them with `oxel diff expected.png actual.png --out diff.png`.

Use `make golden` only for intentional output changes. It rewrites references for the full suite. To use CI's lavapipe output, run `make golden-ci RUN=<id>` with the failed run's ID and the GitHub CLI installed. Use a manual full run for cases outside the default suite. Inspect the changes before committing them.

## Build cache

Before building, linting or testing, Make runs `make sweep`. If `target/` exceeds `TARGET_MAX` (default 7 GiB), it removes workspace release builds first, then workspace debug and test builds if needed. It clears the whole directory only if it still exceeds the limit. Setting `CARGO_TARGET_DIR` skips the sweep.

Development builds keep line numbers and incremental compilation. Clippy and tests skip incremental caches. Tests keep assertions, panic locations and function names but omit debug tables. For line numbers in test backtraces, run `CARGO_PROFILE_TEST_DEBUG=line-tables-only make test`. Group related integration tests under `tests/<suite>/main.rs` so they link the engine once per suite.

## Profiling

The manual profiles compare the final simulation state to `tour-720.ron` and `island-1200.ron` in [the demo references](../games/demo/tests/golden/). After an intentional simulation change, run `make -C games/demo profile-goldens` and inspect both diffs. This runs the complete scripts separately from CI and `make golden`.

Use `make profile` on hardware for per-stage timings. `make terrain-walk` renders fixed viewpoints and `make terrain-timing` times the walk. Use the same driver, display resolution and canvas scale when comparing runs. Keep generated reports under `target/`.

## Regenerating assets

The demo builds from checked-in assets. Rebuilding them is optional. The [asset guide](assets.md) explains the formats and previews.

| Command | Output |
| --- | --- |
| `make preview ASSET=model/crate` | Contact sheet in `target/preview/` |
| `make terrain-maps` | Island maps in `target/terrain-maps/` |
| `make look-maps` | Scanned materials for the look tool and demo |
| `make terrain-materials` | Terrain material maps |
| `make bodies` | Human meshes and material maps using Blender and MPFB2 |
| `make creatures` | Creature meshes using Blender |
| `make anims` | Human and creature clips |

Source downloads live under the ignored `.scratch/` directory. Fetch the scanned maps with `python3 tools/look/fetch_scanned.py` or `python3 tools/terrain/fetch_terrain.py` before repacking them. The body target fetches its own inputs. Cargo cleanup and `make sweep` can discard everything under `target/`.

## README crate map

The [captions](../tools/crate-map/crates.toml) describe each crate. Cargo supplies the version, counts and dependency markers. The [pixel grids](../tools/crate-map/art.toml) define the landscape, wordmark and icons.

Run `make crate-map` and `make crate-map-check` with Python 3.11+, `rsvg-convert`, `fc-match`, Adwaita Sans and JetBrainsMono Nerd Font. If the bytes drift, check the fonts and renderer first. The reference uses Adwaita Fonts 51.0, Nerd Fonts 3.5.1, librsvg 2.63.5, Cairo 1.18.6, Pango 1.59.0 and Fontconfig 2.18.4.
