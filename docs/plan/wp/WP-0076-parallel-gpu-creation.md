---
id: WP-0076
title: Make opening a GPU safe from parallel threads
milestone: M3
lane: app
status: todo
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
- [ ] Reproduce with `RUST_TEST_THREADS=2` on the `boxes` test binary.
- [ ] Serialize the racing calls in `gpu.rs`.
- [ ] Parallel-open regression test; docs.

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

## Review

## Try it

## Handoff
