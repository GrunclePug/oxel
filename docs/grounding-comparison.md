# Grounding planner comparison (WP-0106)

The comparison uses the round-10 candidate preserved in
`grounding-planner-round10.json`, compiled as a test-only walker beside the
current conventional implementation. Production grounding is unchanged.

## Method

`games/demo/tests/grounding_comparison.rs` runs both paths with the same current
controller, capsule, input and animation clocks. Body heights are 1.4, 1.8
and 2.1 m. Fixtures are the 20-degree slope and the complete hall collision
blueprint. Each starts with 60 idle ticks, then walks, releases at 149, 161,
199 or 211 for 1, 3, 5 or 9 ticks, and resumes walking. The slope runs through
tick 359; stairs run for `120 + 7560 / height_dm` ticks, through the deck and
subsequent fall. None reads later input. The archive repeats current requested
travel in its own forecast.

Every tick samples the real rig, applies the returned contacts, and composes
it. Measurements are planted-ball error against a fresh ray beneath the final
posed ball, absolute displacement of every bone, and every bone's change in
authored-relative correction. Original limits are 30, 150 and 30 mm respectively.
Planting requires the same baked weight of at least 0.7 and authored ball height
within 5 mm of rest as the slope cancellation harness. Motion includes every
bone regardless of contact weight. The first 30 settling ticks and the fall
beyond the hall's z=8 deck are excluded from physical bounds. The recording
continues after the first violation, and a missing support ray is a failure.
No solver feasibility flag substitutes for these measurements. Infeasible
results are measured as returned; an absent pose is sampled without correction.
The status counters are literal API flags: conventional grounding can return
no pose on neutral flat support and never reports a feasible forecast. Those
flags alone are not counted as physical failures.

The timer covers movement, clock updates and grounding. It excludes rig sampling,
physics validation rays used only for measurement, asset loading, and report
formatting. All fixture ticks contribute to p95, p99 and maximum, with the
maximum's tick recorded. Runs are serial and do not overlap builds or another
measurement. Timings are observations on this machine, never simulation input
or a deterministic work guarantee. No quiet-machine claim is made, and these
wall times include scheduling delays. The total simulation budget is 2 ms
(SPEC section 2), including systems beyond this one walker. Both tail latency
and the worst tick matter.

The test-only archive differs only at compatibility boundaries: composed reach
uses today's exact integer-phase idle/walk bank, the vector metric's renamed
`factor` replaces `displacement`, and new `GroundShape` fields take their old
semantics (`pelvis_z: None`, `canonical: false`). An independent sampled-rig
test checks the bank across every walk phase and both eight-tick fades.
Today's vector factor is algebraically equivalent to the archived integral,
but accumulates its terms in a different order. These are measurements of the
adapted candidate against current tables and interfaces, not a claim of
bit-for-bit reproduction of the historical build or its iteration counts.
Diagnostic and archived unit-test cfg blocks are disabled, so captured strings,
diagnostic clocks and the test-only alternate solver do not inflate timing.
The current 128-unit request and unrestricted work are measured independently.

## Decision and measurements

**No-go.** Keep conventional grounding as the default. The preserved planner
does not meet every original physical bound under either work setting, and
unrestricted work misses the worst-tick budget by up to 96 times. Today's stair
planner demonstrates physical accuracy on the representative runs below, but
its searches also miss the execution budget. No runtime planner, selection
policy, save format, asset, version or reference image changes in this WP.
The first experimental round supplies the no-go decision. Builder round 2
reconciles documentation with WP-0106's 2026-11-16 re-evaluation and retains
the completed measurements and reproductions. No second experiment is needed.

The complete [288-row report](grounding-comparison.json) records every case's
physical maxima, their ticks and bones, first violation, solver status counts,
work, timing percentiles and worst tick. Each table row below is the maximum
over its 16 release/length cases; different columns may come from different
cases. P95 is the largest per-case p95, not a pooled percentile. Passing counts
require all three original physical bounds over the complete recording.

| Method | Terrain | Height m | Sole mm | Absolute mm/tick | Correction mm/tick | Physical passes / 16 | Worst p95 ms | Worst tick ms |
| --- | --- | ---: | ---: | ---: | ---: | ---: | ---: | ---: |
| Conventional | Slope | 1.4 | 0.000086 | 104.598 | 52.076 | 0 | 0.008186 | 0.036830 |
| Conventional | Slope | 1.8 | 0.000110 | 134.204 | 66.955 | 0 | 0.008175 | 0.014828 |
| Conventional | Slope | 2.1 | 0.000128 | 156.408 | 78.114 | 0 | 0.008235 | 0.016612 |
| Conventional | Stairs | 1.4 | 37.778 | 133.952 | 157.247 | 0 | 0.034706 | 0.100461 |
| Conventional | Stairs | 1.8 | 25.000 | 236.840 | 221.888 | 0 | 0.030247 | 0.126791 |
| Conventional | Stairs | 2.1 | 25.000 | 215.614 | 159.698 | 0 | 0.031209 | 0.108546 |
| Planner, 128 units | Slope | 1.4 | 26.512 | 83.116 | 28.076 | 16 | 0.351738 | 1.605550 |
| Planner, 128 units | Slope | 1.8 | 25.998 | 99.923 | 28.370 | 16 | 0.655055 | 1.732841 |
| Planner, 128 units | Slope | 2.1 | 34.288 | 118.899 | 31.896 | 9 | 1.628985 | 1.959853 |
| Planner, 128 units | Stairs | 1.4 | 258.237 | 314.994 | 315.065 | 0 | 1.827261 | 2.202554 |
| Planner, 128 units | Stairs | 1.8 | 270.000 | 352.402 | 337.459 | 0 | 1.828303 | 2.154633 |
| Planner, 128 units | Stairs | 2.1 | 270.100 | 409.251 | 394.888 | 0 | 1.808416 | 2.240717 |
| Planner, unrestricted | Slope | 1.4 | 26.512 | 83.116 | 28.076 | 16 | 0.339595 | 1.577347 |
| Planner, unrestricted | Slope | 1.8 | 25.998 | 99.923 | 28.370 | 16 | 0.671936 | 4.751385 |
| Planner, unrestricted | Slope | 2.1 | 34.268 | 119.454 | 31.896 | 6 | 1.548712 | 192.061954 |
| Planner, unrestricted | Stairs | 1.4 | 215.897 | 83.049 | 28.732 | 0 | 8.807660 | 150.393812 |
| Planner, unrestricted | Stairs | 1.8 | 253.950 | 105.062 | 32.115 | 0 | 8.455060 | 142.878486 |
| Planner, unrestricted | Stairs | 2.1 | 270.584 | 359.682 | 339.342 | 0 | 3.129064 | 158.652517 |

No measured request exceeds its 128-unit limit. Unrestricted work reaches
15,590 units. The largest archived-planner tick is tall slope tick 201 at release
149, length 3. A passing p95 for one walker cannot establish a worst-tick budget
or headroom for other simulation
systems and additional walkers.

Conventional grounding's approved WP-0057 fallback deliberately retired the
30 mm correction-motion bound, so its zero counts against the original three
bounds do not reverse that approval. These stair values are conventional
contacts, not the separate stair API. The new slope timing at height 2.1,
release 211, length 1 also measures **156.407696171 mm absolute motion of
calf_l at tick 212**, beyond the still-active 150 mm limit. This was recorded
before any runtime edit, pinned, and logged for follow-up; this WP does not
alter conventional behavior to conceal it.

The current stair API was separately measured on the same hall and release
161, length 1 at all heights. `prepare_stair_ground` includes all phase trials
and recovery calls inside the timed tick. These are three representative
runs, not another full timing matrix or a global upper bound.

| Height m | Sole mm | Absolute mm/tick | Correction mm/tick | p95 ms | p99 ms | Maximum ms | Worst tick |
| --- | ---: | ---: | ---: | ---: | ---: | ---: | ---: |
| 1.4 | 29.482592 | 90.956511 | 29.479311 | 10.572631 | 194.162156 | 3290.234350 | 228 |
| 1.8 | 29.496802 | 112.296876 | 29.486232 | 11.570256 | 456.528351 | 5690.951152 | 276 |
| 2.1 | 29.499972 | 129.495646 | 29.493304 | 1180.076500 | 1785.953025 | 3419.954226 | 156 |

All three have no current rejection, no missing support and no physical
violation. The API reports zero work even on these expensive ticks, so that
field is not an execution cap for stair preparation. WP-0082's existing
51-case [physical matrix](grounding-stairs-matrix.json) is retained unchanged;
its inputs and runtime did not change. Its release timings are offset by
one relative to this direct zero-based walker harness, which does not run
through `SimRunner`'s initial tick-0 snapshot.

Raw release logs are `.orchestration/tasks/wp0106-comparison.log` (52.44 s,
exit 0) and `wp0106-stair-tail.log` (81.40 s, exit 0). These test exits mean
the measurements completed; the original physical gates reject the archived
candidate as the numeric report shows.

## Reproduce

```sh
make -f docs/grounding-comparison.mk check
make -f docs/grounding-comparison.mk sweep
make -f docs/grounding-comparison.mk stair-tail
```

`check` validates grid completeness, current bake compatibility, seven unchanged
conventional baseline runs, and an actual 31.715358377 mm planted-sole failure
of the 128-unit tall planner (release 149, length 9, tick 192).
`sweep` prints and checks every row against the independent recorded physical
pins in `games/demo/tests/fixtures/grounding-comparison.ron`; changed maxima,
first violations or work counts fail it. Wall time is never pinned. The
original-bound failures remain visible even when these evidence checks pass.
`stair-tail` measures today's phase trials and recovery at every height and
asserts all three physical bounds. Run timing targets serially.

`grounding-comparison-extract.py` documents the exact source adapters used to
restore the archive. No archived solver tuning was done. The pinned data was
recorded before adding the comparison assertions, with runtime source unchanged.

## Rejected solves and remaining scope

WP-0106's 2026-11-16 re-evaluation permits this measured no-go to proceed to
independent review under the unchanged acceptance criteria and physical bounds.
Rejection fallback and conventional-grounding fixes are deferred to separately
owned follow-up work. Passing evidence checks records the measured failures;
it does not certify the rejected planner or relax conventional bounds.

Holding old solved joint angles while the gait advances is not a safe fallback:
WP-0082 review 2 measured feet hundreds of millimetres off the treads. A game
must keep walking after rejection and recompute conventional contacts for the
current gait, rather than turn a forecast failure into a gameplay precondition.
The low-level stair API currently returns no pose for current rejection and
preserves its last applied certificate; forecast failure alone may still return
a valid current pose. Its result does not impose an abort on callers.

The demo's supported-current-rejection abort in `games/demo/src/stairs.rs`
remains unresolved. The orchestrator must retain a follow-up owning that call
site and the engine rejection API together, with physics/demo tests and exact
save-continuation coverage for conventional contacts recomputed from the current
gait after rejection. This deferral leaves SPEC's certified stair-publication
contract unchanged.

Separate follow-up work must reproduce and correct the flat-to-uneven
turn-reserve concern and the pinned 156.407696171 mm calf_l absolute motion
at height 2.1 m, release 211, length 1, tick 212. The measured 5690.951152 ms
stair search also remains unresolved. General grounding detail scheduling
remains deferred as SPEC states. Production behavior and all measurement
inputs remain unchanged, so the completed replay, release build and full
workspace test evidence are reused.
