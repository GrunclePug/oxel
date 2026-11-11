---
id: WP-0054
title: Let several processes write the same terrain cache at once
milestone: M4
lane: terrain
status: done
depends_on: []
builder: code-simple
reviewer: review
owns: [crates/oxel-terrain/src/cache.rs, crates/oxel-terrain/src/tests.rs, crates/oxel-terrain/tests/**]
delegate: none
mode: single
skills: []
---

## Goal
Two processes that generate the same terrain cache at the same time (for example, two headless runs started in parallel on a cold cache) both succeed, and the cache file they leave is complete and loads.

## Context
- `World::load_or_generate` (`crates/oxel-terrain/src/lib.rs`) generates the world when the cache file `<name>-<key>.bin` is missing, then calls `cache::save` (`crates/oxel-terrain/src/cache.rs`, `save`).
- `save` writes every cache to the same temporary path, `path.with_extension("tmp")` (`<name>-<key>.tmp`), and renames it into place. Two writers of the same cache share that temporary file: one can rename the other's half-written file into place, or fail its own rename because the file has already gone.
- Fix: give each writer its own temporary file in the same directory as the cache, so the rename stays atomic on one filesystem. Name it from the cache's file name, the process ID (`std::process::id()`) and a process-wide counter (`std::sync::atomic::AtomicU64`), for example `.<name>-<key>.bin.<pid>.<n>.tmp`. The counter keeps threads in one process apart, and the PID keeps processes apart. No `rand` (CLAUDE.md) and no wall-clock time.
- Keep write-then-rename. When the write or the rename fails, remove the temporary file (ignoring a failure to remove it), then return the original error.
- The last rename wins. Both writers produce identical bytes for the same recipe and generator version, so either result is correct.
- This WP covers only the terrain cache. The save-slot writers in `oxel-core` (`save.rs`) and `oxel-app` (`window.rs`) are out of scope.

## Deliverables
- Unique temporary names in `cache::save`, with cleanup on failure.
- A test with concurrent writers.

## Steps
- [x] Give `save` a unique temporary name per writer, and remove the temporary file on failure.
- [x] Add the concurrent-writer test and a test that two names never repeat.

## Acceptance criteria
1. A test starts at least eight threads, held at a `std::sync::Barrier`, that all call `cache::save` for the same world and path in a `tempfile` directory. Every call returns `Ok`, `cache::load` then reads the file back to an equal world (or equal encoded bytes), and no `*.tmp` file is left in the directory.
2. A test checks that two temporary names built for the same cache path in one process differ, contain the process ID, and are in the same directory as the cache.
3. When the write fails, `save` returns `TerrainError::Io` and leaves no temporary file behind. A test covers this, for example by making the cache path a directory so the rename fails.
4. Cache contents and the cache key are unchanged: existing cache tests and the demo's terrain tests pass.
5. `make lint` and `make test` pass.

## Verify
```
cargo test -p oxel-terrain
```

## Out of scope
- File locking, or letting a second process wait for the first instead of generating the world too.
- Temporary files written by save slots or by any other crate.

## Progress log
- 2026-11-11 01:21 [runner] round 1 started for builder code-simple
- 2026-11-11 01:42 [builder agy-flash-high] Gave save a unique temporary name per writer with cleanup on failure
- 2026-11-11 01:43 [builder agy-flash-high] Added concurrent writer tests and unique temporary name tests; Try it and Handoff written
- 2026-11-11 01:44 [runner] builder session ran on agy-flash-high
- 2026-11-11 01:44 [runner] verification skipped: the builder's wpo verify passed on this tree (only the WP file changed since)
- 2026-11-11 01:44 [runner] independent review: routes of gemini models are left out (the builder's)
- 2026-11-11 01:51 [runner] reviewer session ran on gpt-sol-xhigh
- 2026-11-11 01:51 [runner] verified and review passed; done

## Review
### Review 1, round 1 (gpt-sol-xhigh for review, 2026-11-11 01:51)
No findings in cache naming, atomic replacement, failure cleanup, determinism, tests, or changed documentation.

Verified:

- Try it: 3 passed.
- Terrain suite: 35 passed.
- Demo terrain: 3 passed, 1 ignored.
- `make lint` and `git diff --check`: passed.

Full workspace `make test` was not rerun. No files edited.

VERDICT: PASS

## Try it
```
cargo test -p oxel-terrain -- concurrent_writers temporary_names save_failure # all 3 tests pass: concurrent writers, unique names, failure cleanup
```

## Handoff
- In `crates/oxel-terrain/src/cache.rs`:
  - Added `temp_path` producing unique temporary paths `.<name>.<pid>.<n>.tmp` using `std::process::id()` and atomic counter `AtomicU64`, located in the same directory as the target cache file.
  - Updated `cache::save` to write to the unique temporary file and rename it into place.
  - On write or rename failure, `save` removes the temporary file (ignoring cleanup errors) and returns `TerrainError::Io`.
- In `crates/oxel-terrain/src/tests.rs`:
  - Added `concurrent_writers_all_succeed_and_leave_valid_cache`: 8 threads synchronized at a `Barrier` concurrently save the same world to the same path; all calls succeed, the loaded cache matches the original world hash, and no `.tmp` files remain.
  - Added `temporary_names_are_unique_contain_pid_and_share_directory`: checks temporary names differ, contain the process ID, and share the directory of the cache.
  - Added `save_failure_returns_io_and_cleans_up_temporary_file`: verifies that rename failure (target is a directory) and write failure (parent directory missing) return `TerrainError::Io` and leave no temporary files behind.
- Verified: `cargo test -p oxel-terrain` (all 35 passed), `cargo test -p oxel-demo --test terrain` (3 passed), `cargo clippy --workspace --all-targets --locked -- -D warnings` (clean).
