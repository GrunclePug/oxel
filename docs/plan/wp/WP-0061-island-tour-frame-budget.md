---
id: WP-0061
title: Bring the moving island tour within the 40 ms frame budget
milestone: M3
lane: world
status: blocked
depends_on: [WP-0041, WP-0042, WP-0062, WP-0071, WP-0095]
builder: code-hard
reviewer: review
owns: [crates/oxel-render/**, crates/oxel-terrain/**, games/demo/Makefile, games/demo/tools/**, games/demo/tests/**, SPEC.md, docs/performance.md, docs/stability.md]
delegate: none
mode: single
skills: []
---

## Goal
The demo's 1,200-tick moving island tour, with foliage and water, renders on lavapipe at 384x216 within the 40 ms mean frame budget of SPEC 2, like the gallery tour already does, without giving up pixel stability or the look.

## Context
- SPEC 2 (headless budget: 40 ms mean frame on lavapipe), SPEC 7.11 (terrain shadow caster levels), SPEC 8.6 (rotation targets), `docs/performance.md` ("Forest foliage measurement (WP-0041)").
- **Why this WP exists.** The owner's WP-0041 decision (2026-11-11): foliage's own criterion became "adds at most 15 ms over the bare island tour, and the gallery tour holds 40 ms", and a separate WP brings the island tour itself to 40 ms. In WP-0041's exclusive-window run the island tour measured 47.091 ms with foliage and 41.292 ms without it (GPU shadows about 11 ms, world about 32 ms, composite 2 ms), so even the bare island misses the budget. WP-0042 adds water to the same tour; measure with it.
- **Find the cost first.** Profile the tour per pass (shadows, world, composite) and per frame over the route, and name where the time goes (terrain patches, far terrain, foliage near meshes and impostors, water, shadow cascades, culling on the CPU) before changing anything. Record the breakdown in `docs/performance.md`.
- **Allowed levers**, in rough order of preference: culling and batching that change no pixels; cheaper far terrain and impostor work at distances where the canvas can't show the difference; cascade and caster tuning within SPEC 7.11's levels. Anything that changes a golden must be inspected and named in the Handoff. Lowering the canvas resolution, the view distance, the 40 ms budget or the SPEC 8.6 targets changes the spec: stop and ask.
- **Measuring.** Timings are only valid on a quiet machine. The tour guard (`make -C games/demo foliage-tour`) compares against the bare island and the gallery; extend it (or add a target) so it also holds the island tour with foliage to 40 ms. Run timing checks serially, never alongside other render jobs, and report the machine's load average next to every number. If the machine is loaded, say so and stop timing: the coordinator reserves a quiet window.

**Re-evaluation note (2026-11-13).** The first two builder rounds stopped on the
same external contention before baseline profiling; a more capable model
cannot provide a quiet host. Separate untimed preparation from measurement:
the builder may inspect profiling support and prepare per-frame route and
component-isolation instrumentation in the owned renderer, tests or tools
before the window, without optimizing production rendering. The existing
summary `profile.txt` alone does not provide the required per-frame route
breakdown. Reuse the completed release build when its inputs are unchanged.

The coordinator must reserve a quiet window before dispatching timed work,
letting competing build and render jobs finish first. Confirm quietness
with both load averages and a fresh CPU-activity sample; load averages can
lag. If contention remains, keep the timing work blocked and log the
scheduling dependency rather than immediately repeating a builder round.
Do not collect loaded timings or optimize from them. Once the window is
available, continue at `code-hard` with the baseline first. No acceptance
criterion, budget, view distance, canvas size or stability target changes.

Round 3 completed the untimed preparation. The evaluator independently
reran all six Python tests and `git diff --check`; both passed. External
contention remains: at 20:24, load was 11.64 / 23.14 / 27.17 on 32 CPUs,
and a fresh one-second `vmstat` sample showed 42% user, 3% system and 55%
idle. No baseline or component replay has run. This is a coordinator
scheduling dependency, not evidence that `code-hard` needs escalation.

**Dispatch gate:** leave this WP blocked until the coordinator records an
exclusive measurement reservation and a passing non-rendering preflight
from `python games/demo/tools/quiet_profile.py target/island-profile/coordinator-host.txt`
in this checkout, after competing jobs finish. Keep competing build and
render jobs out of the reserved window. Setting `QUIET_WINDOW=reserved`
only acknowledges the reservation; it does not create one. Do not dispatch
another builder just to retry this gate or repeat completed preparation.
If the preflight fails, log the scheduling dependency and leave the WP
blocked until the coordinator can provide the window. Once it passes,
resume at `code-hard`, reuse unchanged release artifacts, and start with
the full/bare/gallery and component baseline. Each replay still performs
its own fresh preflight; stop timing if contention returns. Runtime
validation of the harness, optimization and all acceptance checks remain
outstanding.

**WP-0071's correction (2026-11-15, decided with Sol).** WP-0071 lands the terrain G-buffer contract correction with the lavapipe +1 ms limit waived, so this WP must account for its entire measured cost: profile the integrated full-look renderer with SSAO and the correct attachments, and meet the island tour's 40 ms mean with foliage and water, alongside the gallery's 40 ms and foliage's 15 ms overhead limits. The exception gives no timing allowance to deduct, and terrain-walk medians don't establish tour-mean compliance.

## Deliverables
- A per-pass cost breakdown of the island tour in `docs/performance.md`.
- The optimizations, with tests where they change behaviour.
- The tour guard holding the island tour to 40 ms, alongside WP-0041's overhead and gallery limits.

## Steps
- [x] Prepare the per-pass, per-frame route and component-isolation measurement harness without timed render runs or production optimization; identify terrain, foliage, water, shadow and CPU-culling attribution.
- [ ] Coordinator dispatch gate: reserve the exclusive measurement window after competing builds and renders finish, record a passing non-rendering preflight with load and fresh CPU activity, then unblock the WP for the next builder. If the host is still busy, log the scheduling dependency and leave this step blocked rather than dispatching another builder.
- [ ] In that window, run the prepared unchanged full/bare/gallery replays and five component omissions serially. Validate the harness on the real route: check exact final dumps and inspect diagnostic captures before interpreting its timings. Fix any harness defect before production optimization.
- [ ] Use those same validated runs to record the baseline per-pass, per-frame route and component breakdown with each run's load in `docs/performance.md`, naming the largest measured costs before optimizing. Regenerate runs only if their inputs changed.
- [ ] Optimize the largest measured costs with the allowed levers; keep goldens unchanged where possible.
- [ ] Measure with the extended guard in the quiet window; record the after breakdown, island and gallery means, foliage overhead and loads. The guard implementation and its three unit tests are already complete; timing acceptance remains open.
- [ ] Verify terrain and forest rotation targets and exact dumps; inspect and name every changed golden in Handoff; run lint and tests.
- [ ] Finish SPEC 2 and `docs/performance.md` updates.

## Acceptance criteria
1. On a quiet machine, the moving island tour with foliage and water has a mean frame time of at most 40 ms on lavapipe at 384x216, measured by the guard; the gallery tour still holds 40 ms and foliage still adds at most 15 ms.
2. SPEC 8.6 rotation targets still hold on the terrain and forest reports; dumps are unchanged (rendering never feeds back).
3. Every changed golden is named in the Handoff with why, and was inspected.
4. `docs/performance.md` records the breakdown before and after, with the load average of each run.
5. `make lint` and `make test` pass.

## Verify
```
make -C games/demo foliage-budget-test
make -C games/demo island-profile-test
make lint
make test
make -C games/demo foliage-tour
```

## Out of scope
- Raising the budget or lowering the canvas, view distance or stability targets (spec changes: ask).
- Weather (WP-0043) and its cost.

## Progress log
- 2026-11-13 20:06 [runner] round 1 started for builder code-hard
- 2026-11-13 20:07 [builder gpt-sol-high] Extended island guard to 40 ms with three passing unit tests and pinned WP-0062 regression; no renderer changes or timings. Blocked by external load: 37.32 / 19.70 / 18.41 and fresh vmstat 99% CPU busy. Coordinator must reserve a quiet window for mandatory baseline profiling before optimization; verify timing is deferred.
- 2026-11-13 20:08 [runner] builder session ran on gpt-sol-high
- 2026-11-13 20:08 [runner] builder reported blocked; a re-evaluation decides whether the block is real
- 2026-11-13 20:08 [runner] re-evaluating: its builder reported itself blocked
- 2026-11-13 20:10 [runner] evaluator session ran on gpt-sol-xhigh
- 2026-11-13 20:10 [runner] re-evaluation decided continue
- 2026-11-13 20:10 [runner] round 2 started for builder code-hard
- 2026-11-13 20:11 [builder gpt-sol-high] Round 2 quietness recheck failed before build: load 69.01 / 42.65 / 27.73 and fresh vmstat 87 percent user, 9 percent system, 4 percent idle. Guard unit tests pass all 3 tests. Release rebuild is in progress; no render jobs or timing measurements started. Baseline profiling and optimizations still require a coordinator-reserved quiet window.
- 2026-11-13 20:12 [builder gpt-sol-high] Round 2 release build passed in 1m 18s; 3 guard tests and git diff --check pass. After build exited, load remained 81.63 / 53.24 / 32.91 and fresh vmstat showed 71 percent user, 5 percent system, 24 percent idle. Updated performance evidence and handoff; status blocked under the WP quiet-machine rule. Coordinator must reserve a quiet window before redispatch for mandatory baseline profiling, measured optimization and acceptance verification. No render jobs, renderer changes or timing claims.
- 2026-11-13 20:12 [runner] builder session ran on gpt-sol-high
- 2026-11-13 20:12 [runner] builder reported blocked; a re-evaluation decides whether the block is real
- 2026-11-13 20:12 [runner] re-evaluating: its builder reported itself blocked
- 2026-11-13 20:14 [evaluator gpt-sol-xhigh] Re-evaluation round 2: inspected all four changed paths and the two builder logs. Independently reran foliage-budget-test (3 passed) and git diff --check (passed). External contention persists: load 49.05 / 49.28 / 32.83; fresh vmstat 56 percent user, 4 percent system, 39 percent idle. No timing/render jobs started. Revising WP sequencing to separate untimed profiling preparation from the coordinator-reserved quiet measurement window; acceptance criteria remain unchanged.
- 2026-11-13 20:15 [runner] evaluator session ran on gpt-sol-xhigh
- 2026-11-13 20:15 [runner] re-evaluation decided revise
- 2026-11-13 20:15 [runner] round 3 started for builder code-hard
- 2026-11-13 20:21 [builder gpt-sol-high] Prepared per-frame route CSV replay and serial component-isolation harness; Python route and budget tests pass 6 tests, scoped clippy passes, release diagnostic build is running. No timed render or production optimization. Coordinator quiet-window reservation remains required.
- 2026-11-13 20:23 [builder gpt-sol-high] Round 3 untimed harness preparation complete: release build passed 29.26 seconds, 6 Python tests passed, renderer profiling gate test passed 1 test, scoped renderer/demo clippy and diff check passed. Host preflight rejected load 18.56 / 29.93 / 29.63 with fresh CPU 45.36 percent busy on 32 CPUs. Status blocked: coordinator must reserve quiet window before baseline and component renders; no timed renders or production optimization, all acceptance criteria remain open.
- 2026-11-13 20:23 [runner] builder session ran on gpt-sol-high
- 2026-11-13 20:23 [runner] builder reported blocked; a re-evaluation decides whether the block is real
- 2026-11-13 20:23 [runner] re-evaluating: its builder reported itself blocked
- 2026-11-13 20:25 [evaluator gpt-sol-xhigh] Re-evaluation round 3: inspected tracked diffs and all four new harness files plus builder logs. Independently reran foliage-budget-test and island-profile-test: all 6 Python tests pass; git diff --check passes. Fresh host check at 20:24: load 11.64 / 23.14 / 27.17 on 32 CPUs; vmstat fresh sample 42 percent user, 3 percent system, 55 percent idle. No render or timing jobs started. Revised Context and Steps and set status blocked: coordinator must record an exclusive measurement reservation and passing non-rendering preflight before another code-hard builder dispatch; preparation is complete. Resume with runtime validation and unchanged full/bare/gallery/component baseline, reusing unchanged release artifacts. No acceptance criterion weakened; full verification remains outstanding.
- 2026-11-13 20:26 [runner] evaluator session ran on gpt-sol-xhigh
- 2026-11-13 20:26 [runner] re-evaluation decided revise
- 2026-11-13 20:26 [runner] round 4 started for builder code-hard
- 2026-11-13 20:27 [builder gpt-sol-high] Round 4 dispatch gate unmet: no target/island-profile/coordinator-host.txt exists in the assigned checkout and no exclusive measurement reservation or passing coordinator preflight is recorded in the WP. Restored status blocked and recorded handoff. No build, test, render or timing retry performed. Coordinator must reserve the exclusive window after competing jobs finish and record a passing non-rendering preflight before redispatch; preparation is complete and all remaining acceptance work still awaits that scheduling dependency.
- 2026-11-13 20:27 [runner] builder session ran on gpt-sol-high
- 2026-11-13 20:27 [runner] builder reported blocked; a re-evaluation decides whether the block is real
- 2026-11-13 20:27 [runner] 3 re-evaluations have not made it converge; handed to the orchestrator
- 2026-11-13 20:40 [orchestrator] held behind WP-0071 (depends_on) until a quiet window can be reserved; the coordinator writes the reservation and preflight before the next builder round
- 2026-11-14 13:35 [orchestrator] no longer held behind WP-0071 (it lands only a small contract correction; merge it before final 40 ms verification if it lands first); still blocked until the coordinator reserves a quiet window

## Re-evaluation
### After round 1 (gpt-sol-xhigh, 2026-11-13 20:10)
Host contention is confirmed: 95% CPU busy, load 55.07 / 32.16 / 23.16. The guard change is appropriate; profiling and optimization remain outstanding. `git diff --check` passes.

The coordinator should reserve a quiet window before redispatch. Continue at `code-hard`: rebuild, recheck quietness, profile passes and route segments, optimize measured costs, then verify timing, stability, dumps, lint and tests. Keep all acceptance criteria unchanged.

DECISION: continue
### After round 2 (gpt-sol-xhigh, 2026-11-13 20:15)
Revised [WP-0061](/home/grunclepug/code/.worktrees/oxel/t3-3938a50b-2b2e3be20d255268/docs/plan/wp/WP-0061-island-tour-frame-budget.md:26) to separate untimed profiling preparation from measurement and require a coordinator-reserved quiet window before timed work.

Both rounds hit real host contention. Recheck: load 49.05 / 49.28 / 32.83; fresh CPU sample 39% idle. Immediate retries cannot resolve that dependency.

All three guard tests and `git diff --check` pass. Acceptance criteria remain unchanged. Profiling, optimization and full verification remain outstanding.

DECISION: revise
### After round 3 (gpt-sol-xhigh, 2026-11-13 20:26)
Revised [WP-0061](/home/grunclepug/code/.worktrees/oxel/t3-3938a50b-2b2e3be20d255268/docs/plan/wp/WP-0061-island-tour-frame-budget.md:26) and set it blocked until the coordinator records a quiet reservation and passing preflight before another builder dispatch.

Preparation is complete. All six Python tests and `git diff --check` pass. Host contention persists: load 11.64 / 23.14 / 27.17, with 45% CPU busy.

Resume at `code-hard` with baseline profiling once the window exists. Acceptance criteria are unchanged; timing and full verification remain outstanding.

DECISION: revise

## Review

## Try it

```
make build
make -C games/demo foliage-budget-test
make -C games/demo island-profile-test
make -C games/demo island-profile-build
```

After the coordinator reserves a quiet window (serial render work only):

```
make -C games/demo island-profile QUIET_WINDOW=reserved
make -C games/demo island-profile-components QUIET_WINDOW=reserved
make -C games/demo foliage-tour
```

The unit tests should pass. Run the tour only in a coordinator-reserved
quiet window, serially with other render jobs: the guard now requires
island and gallery means at most 40 ms and foliage overhead at most 15 ms.
The current unoptimized island is expected to fail its new limit.
The diagnostic targets write per-frame CSV, route summaries, component
captures and exact final dumps under `target/island-profile/`. Compare the
full, bare and component reports before selecting an optimization. The
diagnostic frame timings are separate from the acceptance runner's timings.

## Handoff

Round 4 stopped at the explicit coordinator dispatch gate. The assigned
checkout has no `target/island-profile/coordinator-host.txt`, and the WP
records no exclusive measurement reservation or passing coordinator
preflight after round 3. No builds, tests, render jobs, timing samples or
production changes were repeated. Preparation remains complete; runtime
validation, baseline measurements, optimization and acceptance verification
remain outstanding. The coordinator must record the reservation and passing
preflight before dispatching another builder. A builder dispatch alone does
not satisfy that gate.

Rounds 1–2 partial implementation: extended the existing timing guard with the island
40 ms limit and independent boundary tests for all three budgets. A pinned
regression uses the recorded WP-0062 measurements; the old guard accepted
that over-budget island. `make -C games/demo foliage-budget-test` passed
3 tests. Added this fast guard test to Verify. No renderer, simulation,
golden, SPEC or version changes.

Blocked before baseline profiling by external machine load. Initial load
26.62 / 16.88 / 17.50 rose to 37.32 / 19.70 / 18.41; a fresh one-second
vmstat sample showed 99% CPU busy (86% user, 13% system). No timing or
render jobs were started. Per the WP quiet-machine rule, the coordinator
must reserve a quiet window before work resumes. Profile per pass and over
the route before optimizing; all four steps remain incomplete. Workspace
lint/test and WPO verify were not run: verify includes the timing job that
must wait for the quiet window. The new guard is expected to reject the
current island, and this partial change does not satisfy acceptance.

Round 2 rechecked quietness before building: load 69.01 / 42.65 / 27.73,
with 87% user, 9% system and 4% idle in a fresh one-second vmstat sample.
`make build` passed (release build in 1m 18s), all 3 guard unit tests
passed again, and `git diff --check` passed. After the build exited, load
was 81.63 / 53.24 / 32.91, with 71% user, 5% system and 24% idle.
The external contention remains, so no render or timing job was started.
No additional implementation changes were made. Workspace lint/test and
WPO verify remain deferred; the WP requires baseline profiling before
optimization and a quiet window for the timing command in Verify.
Reserve that window before redispatch; all acceptance criteria remain open.

Round 3 completed untimed preparation (step 1): added ignored full/bare/gallery
route replays, serial fine/far terrain, foliage mesh, impostor and water
omissions, per-frame CSV and route summaries, original workload counts and
exact final-dump assertions. The diagnostic controls are active only with
profiling. Normal rendering defaults, shaders, simulation, goldens, SPEC and
version are unchanged. See `docs/performance.md` for attribution limits.

Validation: `cargo check -p oxel-demo --test island_profile` passed;
`make -C games/demo island-profile-test foliage-budget-test` passed 6 Python
tests; `cargo clippy -p oxel-render -p oxel-demo --all-targets --locked -- -D warnings`
passed; `make fmt` and `git diff --check` passed.
`make -C games/demo island-profile-build` passed in 29.26 seconds;
`cargo test --release -p oxel-render --lib diagnostic_omissions_require_profiling`
passed 1 test (93 filtered out), with compilation in 22.57 seconds.

After compilation, the non-rendering quiet preflight failed as intended:
load 18.56 / 29.93 / 29.63 on 32 CPUs and fresh one-second CPU activity
45.36% busy. Evidence is in `target/island-profile/preparation-host.txt`.
No timed renders were started. No diagnostic captures or dump checks have
run yet, so their runtime validation remains open. No changed goldens to
inspect. Full workspace lint/test and WPO verify remain deferred; verify
includes the guarded acceptance timing, which requires the coordinator's
quiet reservation. Stop redispatching builders for timing until that window
is reserved; continue with the unchanged full/bare/gallery baseline before
choosing any production optimization. Steps 2–7 and all acceptance criteria
remain open.
