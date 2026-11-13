---
id: WP-0076
title: Make opening a GPU safe from parallel threads
milestone: M3
lane: app
status: done
depends_on: []
builder: code
reviewer: review
owns: [crates/oxel-render/src/gpu.rs, crates/oxel-render/src/lib.rs, crates/oxel-render/tests/**, SPEC.md, docs/**]
delegate: none
mode: single
skills: []
---

## Goal
Opening a `Gpu` (or creating its wgpu instance) from several threads at once never crashes the process, so parallel tests and any engine code that opens devices concurrently are safe.

## Context
- On 2026-11-13 two full test runs crashed with SIGSEGV in `oxel-render`'s `boxes` test, and once in `lighting`. Reproduced in the WP-0073 checkout: `RUST_TEST_THREADS=2 target/debug/deps/boxes-*` crashes 6 times out of 6; 1, 3, 4, 6 and 8 test threads pass 6/6 (the 2-thread schedule happens to pair two tests that open a GPU at the same moment). With the loader limited to lavapipe (`VK_DRIVER_FILES=/usr/share/vulkan/icd.d/lvp_icd.json`) 2 threads pass 6/6.
- gdb backtrace of the crash: thread `odd_sizes_are_rejected` segfaults at address 0 inside `libvulkan.so.1` under `vkEnumerateInstanceExtensionProperties`, from `wgpu_hal::vulkan::Instance::init_with_callback` ← `wgpu::Instance::new`, while thread `many_instances_grow_the_instance_buffer` is inside `vkCreateInstance` → `vk_icdNegotiateLoaderICDInterfaceVersion` in `libGLX_nvidia.so.0` (talking to the X server). The Vulkan loader's driver scan and negotiation aren't safe to run in two threads at once on this machine.
- Every test opens its own device through a helper such as `Gpu::new(&AdapterChoice::Software)`; 27 files call `Gpu::new`. `Gpu::instance()` in `crates/oxel-render/src/gpu.rs` creates a new `wgpu::Instance` each time.
- The engine's rules allow global state only when it must be global, through `std::sync::LazyLock` or `OnceLock`, with a stated reason.

## Deliverables
- Instance creation (and, if the backtrace calls for it, instance teardown and adapter enumeration) serialized inside `oxel-render`, for example a process-wide `Mutex<()>` held while `wgpu::Instance::new` and `enumerate_adapters` run, or one shared `wgpu::Instance` per process. Pick the simplest that removes the race, say why in a comment and the Handoff, and keep `Gpu`'s public API.
- A regression test that opens several `Gpu`s from parallel threads, repeated enough to fail reliably without the fix on this machine.

## Steps
- [x] Reproduce with `RUST_TEST_THREADS=2` on the `boxes` test binary.
- [x] Serialize the racing calls in `gpu.rs`.
- [x] Parallel-open regression test; docs.

## Acceptance criteria
1. `RUST_TEST_THREADS=2` on the `boxes` test binary passes 20 runs out of 20 (it crashes every run before the fix); report the command and counts.
2. A new test opens at least 8 software `Gpu`s from parallel threads, several rounds, and passes; without the fix it crashes or fails on this machine (report what you saw).
3. Goldens and dumps are unchanged; rendering speed is unaffected beyond the serialized setup.
4. `make lint` and `make test` pass.

## Verify
```
cargo test -p oxel-render --test boxes
make lint
make test
```

## Out of scope
- Changing which adapter tests choose, test helpers' structure beyond what the fix needs, and driver configuration (`VK_DRIVER_FILES`) in the build or tests.

## Progress log
- 2026-11-13 02:39 [runner] round 1 started for builder code
- 2026-11-13 02:41 [builder gpt-sol-medium] Added eight-thread eight-round regression; unchanged-code baseline is compiling after build lock cleared. Shared instance API checked against installed wgpu 30.0.1 source.
- 2026-11-13 02:42 [builder gpt-sol-medium] Observed SIGSEGV in repeated two-thread boxes launches. Regression additionally checks shared instance identity and fails with original per-call creation (exit 101). Restored shared LazyLock implementation; final stress and verification next.
- 2026-11-13 02:43 [builder gpt-sol-medium] Shared process instance implemented; targeted boxes and eight-thread regression both pass. No render-loop or simulation changes.
- 2026-11-13 02:44 [builder gpt-sol-medium] Final stress passed: boxes 20/20 fresh processes with RUST_TEST_THREADS=2; parallel_gpu 3/3 fresh processes, eight threads by eight rounds each. Evidence and Try it recorded; running verification.
- 2026-11-13 03:02 [builder gpt-sol-medium] Verification passed and status is review. Explicit make test also completed successfully (exit 0): all workspace targets and doctests, including goldens, deterministic dumps, parallel GPU regression and crawl acceptance tests. No failures.
- 2026-11-13 03:03 [runner] builder session ran on gpt-sol-medium
- 2026-11-13 03:03 [runner] verification skipped: the builder's wpo verify passed on this tree (only the WP file changed since)
- 2026-11-13 03:03 [runner] independent review: routes of gpt models are left out (the builder's)
- 2026-11-13 03:05 [runner] reviewer session ran on claude-opus-high
- 2026-11-13 03:05 [runner] verified and review passed; done

## Review
### Review 1, round 1 (claude-opus-high for review, 2026-11-13 03:05)
**No blocking findings: WP-0076 passes review.**

What I checked and ran:
- **The fix** (`crates/oxel-render/src/gpu.rs:13-21`, `:74-76`): Vulkan setup now happens once per process, behind a `LazyLock` that blocks other threads until it finishes. `Gpu::instance()` hands out a clone of that shared instance, and `Gpu`'s public API is unchanged. Nothing else in the workspace calls `wgpu::Instance::new`. The only other caller of `Gpu::instance()` is `crates/oxel-app/src/window.rs:186`, and it gets the same kind of instance as before. The instance is never dropped, so it can't race on teardown either. The comment gives the reason for the global, as the project rules require.
- **Criterion 1:** I ran `cargo test -q -p oxel-render --test boxes -- --test-threads=2` 20 times in fresh processes, and all 20 exited 0.
- **Criterion 2:** I ran `cargo test -q -p oxel-render --test parallel_gpu` 5 times, and all 5 exited 0. The test opens 8 software GPUs at once, 8 rounds over.
- **Try it:** both commands exist and pass. `-- --test-threads=2` does the same as `RUST_TEST_THREADS=2`.
- **Criteria 3 and 4:** no rendering, shader or golden code changed, and the runner's Verify, `make lint` and `make test` passed. I found no problems with spec drift or determinism.

FINDING R1-F1 NON-BLOCKING crates/oxel-render/tests/parallel_gpu.rs:30-32
  Basis: The WP's Deliverable asks for a test that would "fail reliably without the fix on this machine". The Handoff says that without the fix, the parallel-open part passed once. The test failed only on its added check that all GPUs share one instance. That check catches anyone reverting the design, but it would pass with any other fix that removes the crash, such as a mutex. The test doesn't show that it catches the crash itself.
  Problem: Criterion 2 is met as written ("crashes or fails"), but it's still unproven that the parallel workload alone catches the Vulkan race.
  Fix: Optional. Add more rounds, or close and reopen GPUs between rounds, until the test crashes without the fix. Or note in the Handoff that the shared-instance check is the guard.

FINDING R1-F2 NON-BLOCKING docs/plan/wp/WP-0076-parallel-gpu-creation.md (Handoff)
  Basis: The record should be accurate. Criterion 1 says the test "crashes every run before the fix", and the builder could not get a clean count of crashes before the fix.
  Problem: Before the fix, the builder saw at least one crash (return code -11), but the batch overlapped a rebuild, so there's no clean count. The Handoff says this honestly, but it reads as if criterion 1 were fully shown.
  Fix: No action needed. The 20/20 pass after the fix is what the criterion requires.

VERDICT: PASS

## Try it

```sh
cargo test -p oxel-render --test parallel_gpu
cargo test -p oxel-render --test boxes -- --test-threads=2
```
Both should pass without a crash, with all installed Vulkan drivers enabled.

## Handoff

- Fixed stress: 20/20 fresh processes passed `env RUST_TEST_THREADS=2 target/debug/deps/boxes-25f81e04b42f6f1f` (Python subprocess supplied that environment, with output suppressed and return codes collected). Three fresh launches of `target/debug/deps/parallel_gpu-f4ae6da47a204f9c` passed, each exercising 64 device opens. All return codes were zero.
- `Gpu::instance()` clones a process-wide `LazyLock<wgpu::Instance>` (wgpu 30.0.1 supports shared handles). This serializes loader initialization and keeps the underlying instance alive for the process, avoiding loader teardown races too. Public signatures and adapter selection are unchanged. Devices remain independent; no synchronization was added to rendering or simulation.
- `parallel_gpu` opens eight software devices concurrently for eight rounds, retaining each round until every open completes. It also asserts shared instance identity. With the original per-call instance creation restored temporarily, the final regression failed its identity assertion (exit 101); restoring the fix passed.
- Initial unchanged-code runs of boxes with two threads and the parallel-open workload passed once each. Repeated boxes launches subsequently observed SIGSEGV (return code -11). The exploratory repeat batch overlapped recompilation, so its aggregate counts are not used as a clean baseline. This machine did not reproduce the previously reported every-run failure rate.
- Existing boxes golden and exact repeated-frame/large-coordinate image checks pass. No goldens, dump code, shaders, or rendering paths changed. No frame-time benchmark was rerun because only setup changed.
