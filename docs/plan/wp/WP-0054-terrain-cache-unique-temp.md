---
id: WP-0054
title: Let several processes write the same terrain cache at once
milestone: M4
lane: terrain
status: todo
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
- [ ] Give `save` a unique temporary name per writer, and remove the temporary file on failure.
- [ ] Add the concurrent-writer test and a test that two names never repeat.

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

## Review

## Handoff
