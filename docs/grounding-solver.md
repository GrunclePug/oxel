# Grounding solver diagnosis

WP-0057, round 7, 2026-11-14. Accuracy limits and the 240-tick stress
trajectory are unchanged. This investigation precedes planner LOD.

## Reproduction

`games/demo/tests/grounding_solver.rs` compiles the production walker source
with `cfg(test)`. Instrumentation, clocks, solver alternatives and input
capture exist only in that test build. They cannot control runtime state.
The stress harness uses the original single-walker collider, animation
switches, input, pause and restart. Run serially in release, with no other
builds or accuracy tests running:

```sh
cargo test --release -p oxel-demo --test grounding_solver stress_solver_diagnosis -- --ignored --nocapture --test-threads=1
```

This command explicitly selects the reference half-space solver (`diagnose(None)`).
Use `stress_conic_diagnosis` in its place for the current conic solver; the two
diagnostics intentionally exercise different solver paths.

It prints one CSV row per tick and writes exact seeds, previous responses
and 17 forecast inputs to `target/grounding-solver/tick-NNN.txt`. Decimal
f64 values round trip exactly. The retained `crates/oxel-physics/tests/fixtures/grounding-window.txt`
fixture contains ticks 66 through 70; replay needs neither physics nor
animation sampling. Capture includes support planes, normals, tilts,
interpolated leg geometry, scale, origins and rotations.

## Unchanged solver

The test instrumentation reports 16.295714 ms p95. This includes capture
overhead and is diagnostic, rather than a replacement for the untouched
single-walker timing assertion (last round: 19.812943 ms p95).

| Tick | Walk phase | Total ms | Forecast ms | Construction ms | QP ms | Search ms | Outer | Inner sweeps | Trials |
| --- | --- | --- | --- | --- | --- | --- | --- | --- | --- |
| 69 | 9 | 17.583355 | 0.031781 | 0.557366 | 16.157359 | 0.386209 | 60 | 15360 | 146 |
| 94 | 34 | 17.613362 | 0.037832 | 0.563860 | 16.139256 | 0.415746 | 58 | 14848 | 144 |
| 117 | 57 | 18.509732 | 0.037040 | 0.589077 | 16.960464 | 0.446654 | 63 | 16128 | 170 |
| 230 | 80 | 18.515513 | 0.033273 | 0.600158 | 16.928425 | 0.484541 | 66 | 16835 | 181 |

Across all 240 ticks, forecast/construction/QP/search consume
7.801328/47.639324/1189.658044/23.629588 ms. QP accounts for 93.8% of
those measured phases. Forecasting is not the tail's dominant cost.

237 solves meet the 1e-7 nonlinear residual threshold. Three stop at line
search; their forecast feasibility must not be inferred from passing
current-pose tests:

| Tick | Initial residual | Final residual | Worst forecast tick and constraint | Last QP residual |
| --- | --- | --- | --- | --- |
| 0 | 0.038209859945 | 0.007328306222 | 0, sole support | 0.008301531144 |
| 167 | 0.077452356220 | 0.000287003036 | 5, sole support | 0.000298968328 |
| 168 | 0.065689538293 | 0.000314027960 | 4, sole support | 0.000317412096 |

At slow tick 69 the initial residual is 0.134740601395 (right sole
support, forecast tick 16); the final residual is 9.2944e-8 (pelvis bound,
forecast tick 13). Its largest inner residual is 0.003107866471. During
the slow middle of the solve, a QP step is repeatedly cut to one eighth
by nonlinear line search; the worst constraint is sole motion. For example,
outer 21 starts at 0.010775409181 m and proposes a 0.051261874113 control
step, but accepts only rate 0.125. This is repeated nonlinear preparation,
not simply time spent in physics.

## Isolating the cost

Replacing coordinate descent with the existing banded primal-dual reference
QP makes the linear constraints much more accurate, but does not remove
the nonlinear tail: captured tick 69 still needs 51 outer iterations
(58.980727 ms QP), and tick 230 needs 57 (65.349858 ms). The reference
fixes the small line-search stalls at ticks 167/168, but fails the startup
capture with 0.010240672015 m residual after 80 iterations. It is rejected.

Motion constraints are Euclidean balls in endpoint response, and the sum
of absolute pelvis motion and angular knee motion. A tangent half-space
does not bound orthogonal motion, particularly at a zero response
difference where its derivative is zero. Each QP therefore proposes
responses outside the actual motion ball; line search repeatedly reduces
them and rebuilds the linear approximation. Accurate inner half-space
solutions alone cannot fix that geometric mismatch.

The CPU-only structural prototype retains these balls in its convex
subproblem, linearizing only the baked response mapping and scalar support
constraints. A banded factor is shared by its splitting sweeps. The same
complete nonlinear checks remain the final authority. No bone evaluation,
future input, saved forecast or reduced acceptance bound is introduced.

The first isolated test (before allowing a full norm-constrained step)
reduces ticks 66–70 from dozens of outer iterations to five or six. With
regularization 1e-6, they need 172–195 splitting sweeps in total, and
2.83–3.21 ms in the convex solve; residuals are below 1e-8. At 1e-2 and
1e-4 regularization they instead need thousands of sweeps and 56–86 ms;
these are rejected. The isolated benchmark establishes the removed cost,
but does not pass the full timing or posed-rig gates by itself.

## Runtime result

The conic subproblem removes the half-space geometry defect, but its first
full causal candidate still misses timing (33.802586 ms p95). A separating
dual direction proves when a linearized subproblem is infeasible within the
legal control box; returning to nonlinear validation then avoids thousands
of futile splitting sweeps. That reduces p95 to 7.749902 ms without changing
any physical assertion. Preserving the complete causal forecast and repeating
requested movement then passes the CPU prototype's full gate at 0.802712 ms.
This combines a changed convex model and explicit feasibility checks with
retained preparation; it is not a seed-only warm-start retry.

The integrated runtime passes the unchanged single-walker stress guard at
0.754623 ms p95. Both full slope scripts pass at every body size, including
startup and pause/restart: sole 0.026219 m, correction motion 0.028960 m and
absolute motion 0.116235 m. The complete streamed island with the player and
four additional slope walkers passes at 1.568891 ms p95 with the calibrated
deterministic policy. See [performance](performance.md) for before/after
measurements, all twelve policy settings, and the retained unbudgeted guard.

Forecast preparation lives in the walker and survives serialization. The
snapshot keeps its existing compact current contact representation. Full
forecast and current-prefix feasibility are distinct; a failed suffix remains
only a seed, while current support/domain/motion checks decide application.
The solver targets 26 mm internally. The current prefix retains a 28 mm
support/motion guard and 2 mm allowance for interpolation of baked geometry;
the independent posed-rig assertions remain 30/30/150 mm. Non-finite or
inadmissible current output enters bounded preparation or the cheap path.
The renderer remains the only runtime bone evaluator.

## Transition validation

Rank/range crossing, equal-distance key ties, promotion during swing,
demotion, deterministic budget exhaustion and inactive-mode fading have
independent tests. Full policy and walker state round trips mid-transition
produce identical contacts, prepared controls, scheduling and work counts.

One rejected transition used the old angle-space endpoint as the baseline
of a bisection. As the authored clip moved, that endpoint itself ceased to
be admissible: tall tick 273 measured 0.030115751 m actual ball correction,
matching its modeled endpoint. A one-tick response projection fixes that
defect without a forecast or runtime bones. A second case at tall tick 114
exposed the old knee-angle surrogate (0.030979945 m actual correction).
The previously validated baked differential field, including the authored
axis and inactive-IK plane bias, now guards transitions. It is generated by
the build script and evaluated as a table lookup and scalar quadratic at
runtime. No sampled pose enters simulation.

The final 360-tick LOD sequence retains the original 30/30/150 mm assertions
for all three sizes. Its sole/absolute/correction maxima are:

| Height | Sole m | Absolute m | Correction m |
| --- | ---: | ---: | ---: |
| 1.4 m | 0.025999 | 0.082547 | 0.027900 |
| 1.8 m | 0.026099 | 0.101595 | 0.028533 |
| 2.1 m | 0.025999 | 0.114171 | 0.028089 |

Correction and absolute-motion checks include every transition tick; the
sole check applies when full planning is ready. Each size exercises five
saved continuations. The actual 1,200-tick island swim script separately
checks every posed bone: maximum correction 0.025987748 m, and 269 swimming
ticks with grounding entirely absent. Viewmodel arms remain unaffected.

The historical unchanged-solver capture can be replayed without physics:

```sh
cargo test --release -p oxel-demo --test grounding_solver captured_solver_window -- --ignored --nocapture --test-threads=1
cargo test -p oxel-physics recorded_slow_window_preserves_full_nonlinear_feasibility
cargo test --release -p oxel-demo --test grounding_lod -- --nocapture
```

Raw results are retained under `.orchestration/tasks/round7/`. The full
workspace verification and final image/dump checks are recorded in the WP
handoff. No stair accuracy or generic sole-bake claim is added here.
