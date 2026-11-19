# Grounding trajectory spike

The CPU-only harness in `games/demo/tests/grounding/trajectory.rs` records the
investigation of WP-0057 R1-F1. Its recorded poses and access to later ticks
are test facilities. The runtime integration below uses baked geometry and
current state only. Stair findings remain evidence for WP-0082.

WP-0082's new merged-runtime baseline and complete-stance experiments are
recorded in [grounding-stairs.md](grounding-stairs.md). The historical planner
measurements below describe earlier source trees.

## Conventional grounding (round 10, active implementation)

The approved option-C fallback is active. The final option-A integration
failed the unchanged completed-turn gate when an infeasible projection was
rejected: small-body tick 180 measured 172.006 mm correction, 169.275 mm
absolute motion and 110.338 mm planted drift. No further planner research
continues in this work package. `grounding-planner-round10.json` retains the
rejected integration source, while `grounding_planner_reference.rs` under
the physics test support directory retains the previous runtime for the
solver diagnostics. The two complete cancellation recordings, independent
exact-rig reference and precision audit remain in the demo tests. Earlier
planner measurements and rejected designs below are historical evidence.

The runtime now probes support per foot, eases the pelvis, blends end
effectors before renderer-side two-bone IK, and releases targets and tilt
during swing. There is no runtime forecast, numerical solver, work budget
or planner selection. Legacy request/history types remain for the recorded
reference; conventional probes ignore planner selection and clear its history.

Gait changes, correction entry, procedural-turn entry/cancellation/completion
and inactive modes use exactly eight ticks. The saved initial correction
includes its authored markers, so blending does not delay the gait itself.
The final blended sole positions are probed against physics. Start contacts,
markers, elapsed ticks, clip and support mode all survive save/load.

The conventional spike isolated two additional causes of abrupt motion:
blending solved rotations during swing, and underestimating leg reach during
crossfade. A direct exact-rig audit measures up to 26.568 mm difference in
required pelvis lowering, despite much smaller marker-position differences.
The pelvis keeps 10 mm compression and a smooth additional allowance of up
to 30 mm during crossfades, prepared over eight ticks of a terrain turn.
This prevents the first resumed walk tick from adding clearance abruptly.
The pose still comes only from the snapshot; no bones or future input enter
the simulation. The 600 mm lowering cap and 35 degree foot-tilt limit remain.

All original slope/restart fixtures, 36 completed turns and all 660
size/sign/k=5..59 cancellations through tick 419 pass. The cancellation
matrix also checks exact transition lifetimes, saves before/during/after
cancellation and equality at every following tick. Across 661 cancellation
runs (the original case plus the matrix), maxima are 0.000129 mm planted-sole
error, 73.958 mm correction motion and 144.802 mm absolute motion. Contact
and absolute-motion assertions remain 30 and 150 mm. Correction maxima
replace the retired planner-specific 30 mm correction assertion under the
approved fallback. The legacy rotation-blend trajectory-equivalence test
and old 2 mm planner bake-reserve regression remain explicitly ignored;
the active two-bone solver and real-rig physical bounds are retained.

`make -C games/demo grounding-playback` captures 151 measured native
384x216 frames across walk start, foot lift, three cancellation cases and
their entry/stop transitions. It writes standalone playback to
`target/grounding-playback/index.html`. Adjacent native frames were inspected
at walk start and the reported cancellation boundaries; feet remain supported
and the poses progress continuously. The old failure windows no longer
straighten and snap back. Performance and complete-workspace verification
are recorded in `performance.md` and the work-package Handoff.

## Response precision audit (2026-11-14, round 9)

The rejected round-8 controls are recorded for the complete 420-tick tall
negative-90-degree cancellations at k=23 and k=27. Replaying ticks 199..245
without physics compares root, knee, ankle and ball corrections with the
sampled MPFB rig, including the restart crossfade and each contact's yaw and
35-degree-limited tilt. The production runtime is unchanged during this audit.

For each point, write the actual correction as `c[t] = p[t] + e[t]`.
The uncertainty in consecutive correction motion is `|e[t]-e[t-1]|`,
so a position-error maximum alone does not justify a motion reserve.
For support, project the ball error through the current body yaw into
`(0, 1, tan(20 degrees))`, and include the authored ball's horizontal
interpolation error. Authored height cancels from the vertical support
residual used by the acceptance test. These are different uncertainties.

| Recorded controls | Knee position error mm | Consecutive knee error mm | Consecutive ankle error mm | Consecutive ball error mm | Support uncertainty mm |
| --- | ---: | ---: | ---: | ---: | ---: |
| Tall k=23 | 15.841 | 8.817 | 3.540 | 3.985 | 0.910 |
| Tall k=27 | 15.839 | 8.801 | 2.821 | 3.370 | 0.824 |

The old 2 mm reserve covers support here, but fails for knee, ankle and ball
motion. The 8.65 mm ball vector error in k=23 is largely horizontal; its
support-height effect remains below 0.91 mm. Reconstructing the same controls
with exact sampled leg geometry agrees with the renderer below 0.11 micrometre
for all four points. This isolates interpolation error from solver residuals
and stale publication history. The final k=27 candidate has its own measured
error, rather than inheriting the earlier k=23 measurement.

A test-only crossfade bake samples the composed rig offline and interpolates
scalar reach geometry at lookup. A single grid of clip-phase spacing
1/2/4/8 ticks, with eight fade subdivisions, measures the same recorded
controls. One-tick spacing reproduces their exact geometry; two-tick spacing
still permits 2.52 mm consecutive knee error in k=27. Four/eight-tick spacing
also exceeds support and endpoint reserves. No solver guards were tuned.

Exact geometry alone passes the full k=23 recovery, but k=27 still fails:
the first cancellation forecast at tick 227 has a 0.512503 mm sole-motion
violation five ticks ahead. It reaches tick 233 with 30.850678 mm sole error
and 29.961663 mm correction. This rejects a precision-only recovery fix;
current-prefix success is not a feasible continuation certificate.

Diagnostic logs and the archived-source adapter are under
`.orchestration/tasks/r9-*`. They are CPU-only evidence, not a runtime fix
or permission to evaluate bones in simulation. R4-F1 remains open.

The independent whole-recording reference then finds a continuation with
the original turn controls fixed. Its constrained solve uses exact sampled
geometry and the original recorded future states only in the test harness.
Final validation samples the entire rig and casts physics rays beneath the
final posed soles through tick 419:

| Reference | Sole mm | Correction motion mm | Absolute motion mm |
| --- | ---: | ---: | ---: |
| Tall k=23 | 27.938 | 28.960 | 112.703 |
| Tall k=27 | 29.446 | 29.426 | 112.703 |

The k=27 reference needs one whole-sequence constrained update. Changing the
first procedural landing to half the requested pair angle was separately
rejected: sole 30.410 mm at tick 233 and 4,162 work units at cancellation.
No turn-input change is retained. The exact reference establishes a return;
the half-angle search does not establish a need to change turn preparation.

The one-tick crossfade table supports a test-only 29 mm control guard with
a measured 1 mm reserve. The independent knee differential metric differs
by less than 0.010 mm in the audited windows; its inactive-plane bias must
be included when the renderer skips IK. A causal table-only candidate passes
all 660 size/sign/k=5..59 combinations through tick 419, including saved
continuations, complete recovery forecasts and the 60-tick deadline. The
original 36 completed turns also pass, with planted-drift assertions intact.
These runs use unlimited planner requests and do not establish budgeted
recovery.

The real default-policy test, with transition projection work charged,
exposes a separate continuation-cost failure. At tall negative k=23 tick
253, the new terminal sample starts with 136.209 mm support residual.
128 work units buy one outer iteration, 125 splitting sweeps and one trial;
the current prefix is valid but the suffix still has 22.878 mm residual.
The identical captured state solves completely in 159 units: two outer
iterations, 154 sweeps and two trials. Equalizing cone derivative norms is
rejected: their unscaled range is only 1.0..2.491, and it still needs 152
units. No policy budget or acceptance bound has changed. This budget gate
must pass before runtime integration.

The final retained reference validates every bone and actual sole support
through the complete original ticks 0..419, including the preceding walk and
fixed turn. The first two round-9 steps are complete. Causal runtime recovery
is still incomplete: the 660-case passing candidate uses unlimited requests.
The 128-unit policy fixtures are separate, and their valid current prefixes
do not hide failed suffixes.

Further cost experiments are rejected. Equivalent interval constraints need
870 units in the captured window, or 178 after excluding inactive faces.
Retaining dual multipliers repeats the original budget failure. One broad
splitting-relaxation grid (1.0/1.25/1.5/1.75/1.9/1.98) passes
52/0/0/0/0/0 of 60 focused cases; its successful command status means the
diagnostic grid completed, not that any point passed acceptance. A terminal
response extension solves the captured window in 68 charged units but fails
the complete default-policy fixtures elsewhere. No such experiment remains
in runtime code. Work stops under the three-unproductive-experiments rule;
the rejected test-only source bundle and all logs remain under
`.orchestration/tasks/r9-*` for a different structural continuation approach.

Retained checks and fixtures are self-contained in
`games/demo/tests/grounding_model.rs` and its `grounding/` support modules.
The existing `ron` workspace version is a dev-dependency for reading the text
recordings. Final scoped results: three model/reference tests pass, the new
production-bake precision regression fails as expected, and one spacing
diagnostic is ignored. The unchanged runtime cancellation regression still
fails at 82.455447 mm correction with progress 32; four saved continuations
match. Formatting, scoped Clippy for both harnesses and `git diff --check`
pass. No full-workspace, timing, binary-build or WPO-verification pass is
claimed, and R4-F1 is not answered fixed.

## Cancellation recovery spike (2026-11-14, R4-F1)

The unchanged 420-tick tall-body fixture reproduces the review exactly:
negative 90 degrees at tick 200, walking again at 245 after the original
60..150 walk, maximum correction 0.082455447 m, absolute motion
0.122539958 m, and `ground_lod` still at 32 at the end. Measuring support
also throughout the cancellation exposes the first failure at tick 245:
the left ball is 0.083304747 m from support. It was the swing foot of the
cancelled turn. This predates the stale-history failure: at tick 253 the
byte-identical contacts reconstruct a sole response 0.062063617 m away
from their stored response. By tick 265 that discrepancy is 0.307487798 m.
The differential history likewise describes the previous published geometry,
not the correction emitted when those controls are reused under a new clip.

CPU-only candidates retain real-rig posing and final-sole physics probes:

| Candidate | First failure | Sole maximum m | Correction maximum m | Absolute maximum m |
| --- | --- | ---: | ---: | ---: |
| Current-support projection, original angular proxy | tick 267, left calf correction | 0.027057617 | 0.032654347 | 0.112701660 |
| Current-support projection, independent differential metric | tick 267, left calf correction | 0.027228094 | 0.031370875 | 0.112708750 |
| Published forecast, differential metric only at its current prefix | tick 266, left calf correction | 0.027577400 | 0.033705453 | 0.112325170 |

These candidates also cap the terrain turn's swing clearance at 1 cm world
height: the previous 8 cm lift can become an immediately planted WALK foot
on cancellation, so history repair alone cannot satisfy support at that
boundary. Flat turns are unaffected in the spike. A one-tick projection
cannot prepare the later authored straight-leg crossing. A forecast checking
the differential metric only at its current prefix still fails to prepare
that crossing: the prefix becomes infeasible at tick 266. These are rejected
trajectories, not passing acceptance evidence or an infeasibility proof.
The baseline log and candidate traces are under `target/grounding-cancellation-*`.
No candidate establishes the complete causal certificate required for runtime
integration. The prototypes were archived and removed; the runtime and snapshot
schema are restored. The retained active regression still fails, deliberately
leaving R4-F1 open. Its ignored historical trace pins the reproduced failure.

Further diagnosis isolated three additional causes:

* The turn discards requested-motion preparation, and the original return
  forecast holds body heading fixed while walking turns it back. Preserving
  requested movement and forecasting the observed heading step resolves the
  original tall k=45 fixture, with four identical saved continuations.
* Early cancellations inherit the turn's demotion counter. Resetting return
  progress is necessary; otherwise a nominal 32-tick return ends in a few
  ticks. Retaining the differential metric after returning also prevents a
  later knee discontinuity. The spike asserts feasible planning by 60 ticks
  after cancellation and throughout the remainder of the 420-tick run.
* Ball motion does not bound ankle motion when foot yaw and tilt change.
  Normal-body negative k=30 produced a 0.031267195 m `foot_l` correction at
  tick 251 despite a zero forecast residual and an accurate sole response.
  Explicit published ankle-response history and ankle norm constraints remove
  that failure. These responses are derived from baked geometry, not bones.

The knee metric must remain a norm in the constrained subproblem. Replacing
its tangent planes with norm cones reduces one normal-body k=27 solve from
57,483 to 1,968 work units. This is a conditioning improvement, not a budget
pass: later candidates still exceed the 128-unit game budget. A controller
audit rules out the coarse capsule rollout as the remaining error source:
the tall k=23 window differs from exact one-tick rollout by at most 21 nm.

The ankle-history candidate passes all 36 original completed turns, including
planted drift, original motion bounds and saved continuations. Its expanded
matrix still fails. The last three refinements repeat the same remaining
forecast-infeasibility mechanism:

| Rejected refinement | Remaining failure |
| --- | --- |
| Support-derived cold forecast | Tall negative k=23 still loses support at tick 228: 0.031161367 m. |
| Separate endpoint/ankle and knee guards | Tall negative k=26, tick 232: 0.030109024 m ball correction. |
| Use the documented 28 mm support prefix guard throughout forecasting | Tall negative k=27, tick 233: 0.031950959 m sole error; maximum correction 0.031195208 m. |

The last matrix evaluates 596 cases before each failing family stops, **not**
all 660. Its sole/correction/absolute maxima are
0.031950959/0.031195208/0.130499298 m. Its 36 completed-turn cases pass,
with maximum planted drift 0.016023989 m and sole error 0.015937459 m.
Peak recorded full-planner work is 2,079 units at tall positive k=42,
tick 272. Fixed-size transition projection work is still uncharged in the
restored runtime; R3-F3 is not resolved by these experiments.

The k=23 diagnosis explains why a current-only validity check is insufficient.
At cancellation tick 223, the forecast already violates sole-motion at
forecast offset 5 by 0.001060941 m. That violation advances toward the present:
offset 4 at tick 224, 3 at 225, 2 at 226, 1 at 227 and 0 at 228. A
support-derived initialization reaches the same remaining conflict. None of
these failures proves that an admissible trajectory is impossible or that
the specification must change. The next approach needs a feasible complete
return trajectory before publishing its current prefix, including ankle
motion and foot yaw/tilt, within the deterministic work budget.

The required three-unproductive-experiments stop rule applies. The rejected
test-only candidate is stored in
`.orchestration/tasks/r4-recovery-candidate.json`; the companion
`restore-r4-recovery-candidate.py` restores its four source files in this
checkout. Do not treat it as an integration candidate. Detailed logs use
`target/grounding-cancellation-*.log`; all 29 logs and restored-check metadata
are also preserved under `.orchestration/tasks/r4-recovery/` so a target sweep
does not remove them. The current retained regression and historical
diagnostic run with:

```sh
cargo test --release -p oxel-demo --test grounding_recovery cancelled_slope_turn -- --nocapture
cargo test --release -p oxel-demo --test grounding_recovery cancellation_history_trace -- --ignored --nocapture
```

The first command currently fails. The second passes its historical pins:
0.082455447 m correction, 0.062063617 m stale-response discrepancy at tick
253 and `ground_lod == Some(32)` at the end. Four saves reproduce every later
tick, including the frozen contacts. No image, timing, full-workspace or WPO
verification pass is claimed for this continuation.

## Fast chained turns (2026-11-18)

A fast continuation can enter its second pair more slowly than the eased
curve would start. Its speed rises from the incoming sample and falls
toward zero on the first idle tick. The ramp uses the smallest speed
change per tick that covers the arc in the available time. After a
re-aim, it can level off at the nominal eased quarter turn's peak speed
where the arc fits within that limit. Equal-length eased quarters retain
their matching speed curves. Pair durations and foot targets follow their
existing schedules. Saves record the ramp, and pairs already in progress
in older saves keep their curve.

The physics test measures the largest change between successive heading
speeds from the boundary through the first idle tick, in degrees per tick.
Both turn directions gave the same results.

| Ticks per quarter | Aim | First pair | WP-0124 chained pair | Initial ramp through stop | Final ramp through stop |
| ---: | ---: | ---: | ---: | ---: | ---: |
| 10 | 130° | 4.320000 | 10.981333 | 14.488000 | 8.740000 |
| 10 | 170° | 4.320000 | 5.048200 | 10.426207 | 3.370000 |
| 15 | 130° | 2.080000 | 5.027135 | 6.789020 | 2.951111 |
| 15 | 170° | 2.080000 | 3.038138 | 6.571111 | 1.713651 |
| 60 | 130° | 0.000000 | 0.209722 | 0.209722 | 0.209722 |
| 60 | 170° | 0.000000 | 0.112078 | 0.112078 | 0.112078 |

The 40° remainder needs a looser bound at both fast rates. Given a maximum
speed change, each sample is bounded by how fast it can rise from the
incoming speed and still fall to zero in time. The sum of those bounds can
cover 40° only at 8.74° per tick of change for four samples and about
2.951111° per tick for seven. The test allows 8.741 and 2.952 respectively.
At 10 ticks per quarter, the four speeds are 2.52, 11.26, 17.48 and 8.74°
per tick. The 80° remainders at both rates have enough ticks to stay
within the first pair's bound.

A short remainder can also require a lower first sample. At the default
rate a 92° turn leaves just 2° over four ticks. The tangent cap of three
times the average speed limits the first sample to 1.15625° per tick,
down from 1.5° per tick at the end of the first pair. The test allows
0.35° per tick of change at this boundary and 0.57° per tick across the
whole remainder. All tested turns reach the exact requested heading.

## Slope turn transitions (2026-11-14)

R3-F1 reproduced when a procedural turn discarded planner history and
switched directly to target IK, then switched back at completion. The
real-rig regression uses the acceptance fixture's 20 degree box and baked
tracks, both signs of 90, 130 and 180 degrees, idle requests at tick 120 and
requests at tick 200 after walking ticks 60–149. It checks every bone over 400 ticks
after the initial settling period, measuring correction in body space and
absolute motion with the body's world rotation.

| Height (m) | Previous idle completion correction (m) | Previous post-walk entry correction (m) | Fixed maximum correction (m) | Fixed maximum absolute motion (m) |
| --- | ---: | ---: | ---: | ---: |
| 1.4 | 0.137192 | 0.219919 | 0.027795 | 0.081510 |
| 1.8 | 0.179248 | 0.274625 | 0.028370 | 0.099923 |
| 2.1 | 0.211577 | 0.317866 | 0.028960 | 0.112703 |

Terrain turns now retain contact and differential-motion history. Their
initial footprints come from the previous corrected contacts, with support
clearance captured by physics probes. This optional clearance is saved with
the turn. Foot yaw participates in target conversion and the response filter,
so the snapshot retains procedural heading as well as terrain tilt. The
existing bounded filter constrains entry and each step; return to planning
uses its 32-tick blend. An initial candidate that delayed the procedural
targets with the entry blend passed the motion checks but slid up to
0.334854 m while planted; it was rejected. The final path measures at most
0.022666 m planted drift and 0.026386 m sole error across all 36 cases, below
the unchanged 0.05 m and 0.03 m assertions. No simulation bone evaluation is
needed. The regression round-trips
the walker and contacts during the turn and just after completion, checks
every subsequent tick against the uninterrupted run, and requires a return
to feasible planned grounding. Flat turns keep their established direct
path; their footprint regression now calls the full animation-ground API.

```sh
cargo test --release -p oxel-demo --test grounding_lod slope_turns_start_and_finish -- --nocapture
```

## Runtime slope integration (2026-11-13)

`Walker::probe_animation_ground` plans changes in reach direction and signed
flex relative to the authored clip. The build script measures segment lengths
and signed flex once, beside the sole markers. Interpolating the flex scalar
directly avoids reconstructing it from nearly straight crossfaded endpoints.
The renderer adds each angular change to its actual sampled leg and performs
the two-bone solve. The simulation never samples, composes or solves bones.

The causal forecast advances a copy of the capsule for 16 ticks, repeating
observed current travel against current physics and known animation clocks.
It sees no future input or recorded trajectory. A constrained geometry solve
prepares swing and landing while bounding sole response and thigh-angle
change, with a 26 mm planning margin. Actual posed-bone checks retain 30 mm
contact, 30 mm correction motion and 150 mm absolute motion as independent
assertions. The forecast is speculative; the complete runtime test, rather
than a claimed certificate for every forecast window, establishes the bounds.

Only current controls and scalar response history are retained: six angles
and ten response values (128 bytes of f64 data) in optional `GroundPose.shape`.
The next forecast starts from these values; horizon arrays never enter saves
or snapshots. Serializing the prior contacts and resuming produces identical
next contacts at walking, standing and restart checkpoints. Flat terrain
without a correction takes the existing path and omits the new field. Turn
requests retain their procedural world-space footprints and yaw targets.
See [performance](performance.md#grounded-character-simulation-wp-0057)
for cost measurements and rejected optimization variants.

Runtime measurements with the original complete 240-tick slope fixture:

| Height (m) | Sole error (m) | Absolute motion (m/tick) | Correction motion (m/tick) |
| --- | ---: | ---: | ---: |
| 1.4 | 0.026757 | 0.069849 | 0.026993 |
| 1.8 | 0.026938 | 0.092420 | 0.027049 |
| 2.1 | 0.027087 | 0.113425 | 0.027609 |

An additional slope fixture pauses during ticks 120–149 and restarts at 150;
the original fixture is unchanged. Its all-size maxima are 0.027091 m sole
error, 0.113425 m absolute motion and 0.027624 m correction motion. The
carried-hand regression also checks exact pelvis displacement and neutral-pose
preservation for the authored-relative renderer at all three body sizes.

Rejected reduced variants establish why the forecast is retained. Without
lookahead, the first correction failure is tick 74 at each size; the small
body measures 0.033160 m on `foot_l`. One grid tests horizons 2/4/8: the
first failures are respectively ticks 80/80/74 for the 1.8 m body and
80/78/74 for the 2.1 m body. Their correction maxima reach
0.062080/0.039387/0.030410 m. These are rejected designs, not relaxed bounds.
The compact-history 16-tick prototype passes all sizes, then the production
API passes the original and pause/restart fixtures independently.

One uninterrupted `make test` also passes all workspace targets and doctests.
Its grounding suite passes 14 tests with 19 ignored (370.43 s), all nine
headless tests pass (205.50 s), and both island tests pass (615.52 s), including
fresh-process images/dumps, replay and the unchanged simulation-state pin.
The full log is `.orchestration/tasks/grounding-slope-make-test.log`.

At the end of WP-0057, `walking_up_the_hall_stairs` and
`stair_correction_does_not_pop` retained their original stair fixture and
bounds as ignored WP-0082 tests, with stair goldens removed. WP-0082 replaces
the first with runtime playback tests and activates the correction regression
with all three original bounds asserted; see `grounding-stairs.md`. The earlier
stair searches and measured failures below remain historical evidence.

```sh
cargo test -p oxel-demo --test grounding -- --nocapture
cargo test -p oxel-anim relative_leg_flex -- --nocapture
cargo test --release -p oxel-demo --test grounding causal_slope_compact_history -- --ignored --nocapture
```

## Reproduce

```sh
cargo test --release -p oxel-demo --test grounding analytic_probe_matches_renderer -- --nocapture
cargo test --release -p oxel-demo --test grounding recorded_trajectory_feasibility -- --ignored --nocapture
cargo test --release -p oxel-demo --test grounding hard_stance_feasibility -- --ignored --nocapture
cargo test -p oxel-demo --test grounding current_input_rollout_matches_controller -- --nocapture
cargo test --release -p oxel-demo --test grounding reach_space_neutral_and_endpoint_model -- --nocapture
cargo test --release -p oxel-demo --test grounding predictive_requested_movement -- --ignored --nocapture
cargo test -p oxel-demo --test grounding terrain_correction_does_not_pop -- --nocapture
```

The search is ignored by default because it is an explicit development spike.
`recorded_trajectory_feasibility` is the historical fixed-tread search and
still fails. `hard_stance_feasibility` is the passing CPU gate; run it before
`target_blend_feasibility`, which consumes its recorded warm starts.
The original correction regression remains enabled. Release mode substantially
reduces the cost of the numerical search; it needs no renderer or GPU.
The harness writes every tick's targets and posed sole coordinates to
`.orchestration/tasks/trajectory-r4-{stairs}-{height-in-centimetres}.csv`.

## Inputs and checks

The recorder uses the same MPFB rig, idle/walk clips, eight-tick crossfades,
capsules, scaled walking speeds, 20 degree slope and real hall colliders as
`measure` in `grounding.rs`. It records the complete sequences, including the
60-tick standing start, stair pause at 240, restart at 300 and final flat
release. The existing tests, scripts and fixtures are unchanged.

The initial targets reproduce the runtime solver, including targets clamped
at full leg extension. The equivalence test compares every composed bone with
the actual runtime pose, then checks the search evaluator against the renderer
within one micrometre. The starting measurements are:

| Terrain | Height (m) | Sole error (m) | Absolute motion (m/tick) | Correction motion (m/tick) | Worst correction |
| --- | ---: | ---: | ---: | ---: | --- |
| Slope | 1.4 | 0.020169 | 0.099354 | 0.066979 | 61, calf_r |
| Slope | 1.8 | 0.025576 | 0.127741 | 0.086116 | 61, calf_r |
| Slope | 2.1 | 0.029631 | 0.149031 | 0.100469 | 61, calf_r |
| Stairs | 1.4 | 0.025798 | 0.094873 | 0.092015 | 347, ball_r |
| Stairs | 1.8 | 0.027184 | 0.136367 | 0.107189 | 345, calf_r |
| Stairs | 2.1 | 0.026200 | 0.142382 | 0.162843 | 345, calf_r |

The search controls pelvis lowering, each raw sole's x/z position, leg flex
and contact weight. A test-only stair candidate also permits sagittal pelvis
translation up to one quarter of the shorter leg's length. The renderer
evaluation applies that translation through the pelvis parent's inverse
transform, including the imported root scale.

Contact weights cannot exceed the recorded clip weights and reach zero at
the clip's swing peak. Settled flat boundaries compose the original pose
exactly. The final check composes the whole real rig and casts physics rays
under the renderer's final posed soles. It enforces the unchanged 3 cm planted
sole, 15 cm absolute bone motion and 3 cm correction motion limits, with the
same post-settling tick coverage as `measure`, and a 1 mm reach residual limit.
It prints the first violation and the worst correction's tick and bone.

## Search

Round 5 adds `trajectory/constrained.rs`, a separate offline solver. It
enumerates physics-supported tread regions for each complete planted stance,
including neighbouring treads, and searches those discrete assignments. Its
continuous step solves linearized hard inequalities with a primal-dual
quadratic program. These inequalities
cover the final posed sole inside the selected tread, its support-height
interval at every planted tick, reach, parameter bounds, consecutive
corrections and absolute motion. Nonlinear checks follow each step; a
candidate is accepted only after the existing full-rig physics check.
The inner constrained QP uses an infeasible-start primal-dual solve; nominal
and inconsistent coupled-constraint tests check its result. Contact and
correction search margins are 2.95 cm, inside the unchanged
3 cm final assertions. The round-4 CSVs provide a development warm start;
they are not runtime data or an accepted trajectory. If absent, the harness
reproduces that earlier search to generate the warm start. Its failed
intermediate checks do not certify a final path. The final result always
requires the independent composed-rig and actual-physics checks on all six
recordings. Every rejected support assignment prints its first violated
constraint and tick.

Cartesian raw targets exposed a second square-root boundary: during a folded
swing, horizontal reach can approach the chosen flex radius. At normal-body
tick 389, a direction predicted to reduce the maximum residual to
0.000694957 m instead increased it to 0.000741078 m at only 0.0001 of the
step. The hard solver therefore uses sagittal and lateral target angles plus
flex radius. This removes that target-height square root. Conversion checks
preserve the exact posed trajectory within one micrometre; the original
runtime-baseline test also checks the spherical form against the renderer.

Flex-angle coordinates avoid differentiating the square-root singularity at
full extension. A finite-difference Gauss-Newton search couples the complete
recording through consecutive correction constraints; its normal equations
are block tridiagonal. A final feasibility-only phase removes smoothing and
pose-preference costs so those cannot justify violating a constraint. Search
budgets leave ten finite-difference steps inside the actual 3 cm assertions.

For stairs, physics measures the current tread's height and horizontal extent.
These regions constrain the *posed* sole rather than the raw IK target, which
is different when rotations blend. Region constraints guide the search but
never substitute for the final real-support check: a target on the wrong
tread is rejected even if it fits a stored plane. A one-tick necessary bound
also compares consecutive planted support-height intervals. That bound finds
no immediate contradiction in the initial recordings; it is not a proof that
the full trajectory is feasible.

Full-weight target smoothing and whole-stance centroid anchors were examined
before the rotation-blend search. Their partial successes do not establish a
valid final trajectory: full-weight solving does not demonstrate swing fade,
and omitting the exact neutral pose can hide a release discontinuity.

## Rejected designs

These are candidate failures, not proofs that their whole design spaces are
infeasible. The table records the first measured constraint failure after each
search; ticks are from the unchanged stair script. Numerical solver revisions
within a row are not separate runtime designs.

| Candidate | 1.4 m first failure | 1.8 m first failure | 2.1 m first failure |
| --- | --- | --- | --- |
| Coordinate search of full-weight sole targets | Correction, 345 | Correction, 322 | Correction, 200 |
| Full-weight flex coordinates, original tread assignment | Passed measured bounds | Correction, 394 | Correction, 202 |
| Whole-stance centroid assignment, full weight | Passed measured bounds | Correction, 201 | Correction, 202 |
| Full weight with exact neutral boundary | Passed measured bounds | Correction, 93 | Sole, 92 |
| Actual rotation blend, clip-bounded weights | Correction, 225 | Correction, 178 | Correction, 164 |
| Posed support regions, vertical pelvis only | Passed measured bounds | Correction, 176 | Correction, 175 |
| Bounded sagittal pelvis, before tread-interior polishing | Passed measured bounds | Correction, 178 | Correction, 176 |

The full-weight rows do not establish swing fade, even where their measured
contact and motion limits pass. The neutral-boundary and rotation-blend rows
were added to reject that incomplete interpretation. One run with an indexing
error in the added pelvis parameter was discarded; its numbers are not used.

## Round 5 admissible trajectories

The original rotation-blending renderer now has a complete admissible path
on both terrains at every size. `hard_stance_feasibility` passed in 277.21 s;
log: `.orchestration/tasks/trajectory-round5-spherical.log`. Its final table is:

| Terrain | Height (m) | Sole error (m) | Absolute motion (m/tick) | Correction motion (m/tick) |
| --- | ---: | ---: | ---: | ---: |
| Slope | 1.4 | 0.029920612 | 0.065341318 | 0.029887004 |
| Slope | 1.8 | 0.029998655 | 0.083966064 | 0.029958626 |
| Slope | 2.1 | 0.029997258 | 0.098496573 | 0.029992164 |
| Stairs | 1.4 | 0.029498191 | 0.071577196 | 0.029498586 |
| Stairs | 1.8 | 0.029622195 | 0.100120714 | 0.029833000 |
| Stairs | 2.1 | 0.029499588 | 0.117757523 | 0.029499624 |

Reach residuals are below 2e-16 m. The tall recording needs two discrete
changes: the right foot uses the 0.125 m tread for stance 156–184 and the
1.0 m tread for stance 247–328, each one tread higher than its old assignment.
The final posed sole remains on the selected support throughout each stance.
Every rejected assignment's first violation is in the log. A partial candidate
with only the latter change kept all soles within 2.951 cm but failed correction
at tick 204 (3.193 cm); adding the earlier stance choice resolves that failure.
Every-tick traces are `trajectory-r5-hard-{stairs}-{height-cm}.csv` in the
same scratch directory.

A second test-only candidate blends end-effector targets before solving IK,
so support and reach are available to a planner without bone evaluation.
`target_blend_feasibility` passed all six recordings in 101.28 s, log:
`.orchestration/tasks/trajectory-round5-target-final.log`. Its tall stairs
measure 0.029500200 m sole error, 0.117910891 m absolute motion and
0.029801663 m correction motion. An earlier 150-iteration run failed at
tick 200 with 3.138 cm maximum correction; further converging hard solves
passed, without changing any bound. This candidate uses the original
admissible paths as warm starts, with all final physics, full-rig, swing-fade
and flat-boundary checks enabled.

These are offline trajectories, using test-only pose evaluation and recorded
future samples. Neither proof supplies a causal runtime planner. The runtime
correction regression remains open until the simulation contact path passes
the same assertions without future inputs or runtime bone evaluation.

## Rejected causal prototypes

After the feasibility gate passed, a separate one-tick controller was tested
using only current animation clocks, baked endpoints and physics. It forecast
landings by looking ahead in the current clip, predicted travel from the last
body displacement, selected nearby treads, and bounded endpoint correction,
direction change and scalar reach compression. Sampled bones were accepted
only by the independent test adapter and verifier, never by the controller.

It did not produce an admissible runtime path. These experiments were removed
from repository sources, along with the experimental baked-compression field;
the archived source is `.orchestration/tasks/round5-discarded-causal.rs`, with
the matching recorder, build script and core type beside it. Runtime code,
snapshot schema and build tables are restored to their incoming state.

| Candidate | Small slope first failure | Normal slope first failure | Tall slope first failure | Stair first failures (small / normal / tall) |
| --- | --- | --- | --- | --- |
| One-tick endpoint/reach constraints | Correction 61, 3.156 cm | Support 61, 3.175 cm | Support 61, 3.641 cm | Correction 61 / 61 / 61 |
| Height adapter, continuous slope arc, unchanged flat starts | Reach 62, 4.449 mm | Reach 61, 6.174 mm | Reach 61, 6.398 mm | Absolute motion 211 / 163 / 139 |
| Retained zero history and prepared landing arc | Correction 61, 3.100 cm | Correction 60, 3.140 cm | Correction 60, 3.293 cm | Correction 218 / 178 / 154 |
| Baked authored compression scalar | Correction 61, 5.230 cm | Correction 61, 5.713 cm | Correction 61, 6.733 cm | Correction 211 / 163 / 139 |

Logs are `trajectory-round5-causal.log`, `-causal-v2.log`, `-causal-v3.log`
and `-causal-baked.log` under `.orchestration/tasks/`.

One broad 80-point grid varied geometric response budget
(1.5/2.7/4/6/8 cm), landing preparation window (8/16/24/32 ticks) and forward
tread bias (0/0.1/0.2/0.3 leg lengths), with a fixed 1 cm reach-uncertainty
allowance. The real 3 cm sole/correction and 15 cm absolute-motion bounds
were unchanged. Each policy stopped at its first real posed-bone violation;
none completed even the small slope. Depending on response budget, its first
failure was reach at 67 (3.399 cm), or correction at 62/63 (3.195–4.664 cm).
Window/bias variants repeated the same failure within each response budget.
Full log: `trajectory-round5-causal-grid.log`. Do not repeat this grid.

The scalar compression unit test passed, but the controller still failed;
that unintegrated API experiment and its test were reverted. A geometric
surrogate satisfying its own local bounds is not evidence that the composed
rig meets the correction bound. The next causal design must establish this
relationship, retain preparation across clip changes and choose supports
through the landing deadline. A predictive trajectory using known clip clocks,
baked geometry and physics is a candidate to investigate. No result here
authorizes runtime bone evaluation, future input or a SPEC change.

## Predictive authored-relative controls

A continuation spike in `trajectory/predictive.rs` tests a different contact
parameterization. The controller receives build-time endpoint, segment-length
and signed-flex tables, animation clocks, observed displacement and physics.
It controls pelvis displacement and per-leg changes in reach direction and
flex relative to the authored geometry. It never receives a sampled pose or
recorded future input. Only the independent verifier reconstructs the actual
sampled leg and performs IK. That reconstruction remains a function of its
current inputs alone.

The renderer-side experiment adds the flex change to the actual sampled
flex, rather than inferring it from an interpolated absolute target radius.
This avoids amplifying a small crossfade marker error near full extension.
An independent complete-recording check preserves the neutral pose within
0.1 micrometre and measures a maximum endpoint-correction discrepancy of
0.001414622 m for the tested perturbation. Its regression bound is 2 mm.
This is a measured check of that perturbation, not a bound over every control.

The first unsigned-flex candidate fails on the small slope at tick 67:
correction 0.046147952 m despite a geometric residual below 0.000000082 m;
sole error is 0.022469818 m. A signed-flex representation and a consistent
forward/backward bend convention remove this failure. All three complete
slope recordings then pass: the largest measured sole error is
0.026886970 m, absolute motion 0.110813538 m and correction 0.027924307 m.
The verifier retains the original 3 cm/15 cm/3 cm assertions.

That candidate still fails stairs, first at small-body tick 222 (correction),
normal-body tick 180 (support) and tall-body tick 172 (correction). The
forecast has positive constraint residuals before these posed failures, so
the scalar inequalities are not being mistaken for a feasible plan.
Its log is `.orchestration/tasks/trajectory-predictive-signed.log`.

Replacing instantaneous support-height forecasts with a copied capsule
controller's rollout and retaining prepared treads until landing improves
the stair contact measurements to at most 0.026012005 m before failure.
No future input is used: the copied body advances under the observed current
horizontal travel against the current physics world. This candidate still
fails correction at ticks 317/203/173 for the three sizes, respectively
(0.032830819/0.035272741/0.032851230 m). First forecast violations occur at
228/200/162. See `trajectory-predictive-capsule.log`. This is rejected, not a
runtime fix.

One grid covered horizons 8/16/32/48 ticks and stance-centroid lookahead
0/8/16 ticks. None passed all stair recordings; the completed run took
1024.81 s. The table gives the first posed violation for every point;
`C` means correction and `S` means support. All original bounds remain enabled.
Full measurements and the first forecast constraint are in
`.orchestration/tasks/trajectory-predictive-grid.log`. Do not repeat this grid.

| Horizon / centroid | 1.4 m | 1.8 m | 2.1 m |
| --- | --- | --- | --- |
| 8 / 0 | C 317 | C 198 | C 173 |
| 8 / 8 | C 317 | C 198 | C 172 |
| 8 / 16 | C 225 | C 197 | C 173 |
| 16 / 0 | C 342 | C 203 | C 173 |
| 16 / 8 | C 317 | C 203 | C 174 |
| 16 / 16 | S 313 | C 203 | C 173 |
| 32 / 0 | C 342 | C 203 | C 174 |
| 32 / 8 | C 317 | C 203 | C 174 |
| 32 / 16 | C 305 | C 201 | C 176 |
| 48 / 0 | C 342 | C 203 | C 176 |
| 48 / 8 | C 318 | C 201 | C 173 |
| 48 / 16 | S 232 | C 203 | C 175 |

A separate discrete support search evaluates a higher tread during swing,
keeping its choice through landing. At tall-body tick 146 it selects the
0.125 m right-foot tread instead of 0 m, independently finding the earlier
offline trajectory's assignment. Forecast violation falls from 0.040028 to
0.009102 m, but remains positive. The small/normal/tall runs still first fail
correction at 317/197/175, measuring 0.030091308/0.030820872/0.030194110 m.
The run took 145.65 s; log: `trajectory-predictive-treads.log`.

These failures expose another controller defect: a horizon that is already
infeasible can reduce its largest later violation while accepting a smaller
current violation. A separate current-tick feasibility projection is being
tested before applying any controls. A rejected future plan is never reported
as a certificate, and the independent rig checks still decide acceptance.
That test passes every complete slope recording but rejects stairs at
322/202/178 (support/correction/support), with an infeasible current
projection at each failure. The completed run took 421.00 s; log:
`trajectory-predictive-current.log`. A projection cannot restore viability
after an earlier forecast has made an unsuitable support choice.

An independent capsule forecast check then exposed a concrete model error.
Repeating the last *observed* displacement predicts the future capsule as
much as 0.268334184 m away from the real unchanged-input trajectory near a
step. Collision resolution changes that displacement. Repeating the current
*requested* movement through the same controller instead matches the actual
trajectory within 1 nanometre, at all three sizes and the selected preparation
ticks. The verifier stops its comparison when input changes; no later input
is fed to the forecast. Test `current_input_rollout_matches_controller`
passes (6.42 s in debug). Its log is `trajectory-predictive-intent-model.log`.
The requested-movement causal gate follows this diagnostic. It still rejects
stairs at 226/202/178. Selecting the next stance while the current foot is
still planted, with capsule rollout for the stance centroid too, still
rejects those same ticks. These are rejected policies, not feasibility claims.

### Differential motion bounds

An audit transforms the six already admissible target-blend trajectories into
the new contact coordinates and independently rechecks their full rigs and
physics. It shows why the triangle response bound is unsuitable: on tall
stairs it reports 0.089097997 m where the actual knee correction changes by
only 0.029497053 m. Pelvis and leg displacement cancel. It first rejects the
normal stair reference at tick 177 and the tall reference at 154. Increasing
the prediction horizon cannot recover those admissible paths while imposing
this surrogate. Log: `trajectory-predictive-response-audit.log`.

`trajectory/metric.rs` instead bakes a reach-surface differential field before
playback. The controller looks up this field and evaluates a scalar quadratic
motion metric, using two Gauss points along the contact-state change. It
does not reconstruct a knee position, sample a rig, or compose bone
transforms. The source upper-axis direction and the inactive-IK plane residual
are also build-time geometry. This preserves the cancellation in the motion
bound without moving pose evaluation into simulation.

The first metric omitted the inactive-IK residual and measured a 9.256 mm
error at tall stair tick 464, the exact neutral release. Including that baked
residual and the actual neutral root removes the discontinuity. The metric's
maximum error against all six certified full-rig paths is 0.000010903 m.
Using interpolated baked source geometry instead of exact test-only source
geometry measures 0.001252942 m, at tall slope tick 67. Both audits pass;
logs: `trajectory-predictive-metric-bias.log` and
`trajectory-predictive-interpolated-audit.log`. These are measured errors on
the reference paths, not a universal error proof.

The metric-based causal candidate also fades the *spatial* endpoint change
during swing. Its limit follows the diameter of the reachable leg plus foot,
multiplied by the clip's contact weight. A linear bound on flex-angle change
was unnecessarily restrictive near straight reach. The actual test limits
remain 3 cm contact, 15 cm absolute motion and 3 cm correction. The search
leaves a 0.5 mm guard and additional interpolation room during crossfades.

This candidate passes the three complete slopes and the complete 1.4 m stair
recording. Small-stair maxima are 0.029500024 m sole error, 0.096182043 m
absolute motion and 0.029501555 m correction. It rejects the 1.8 m restart at
304 (0.032692933 m foot correction) and tall stairs at 226, before the pause.
Log: `trajectory-predictive-baked-metric.log`, 230.09 s. No runtime integration
or image regeneration follows that incomplete result.

A subsequent controller audit found that shifting the warm start wrapped its
current control into the far end of the horizon. That shift is corrected to
repeat the old tail. The next candidate preserves the previous feasible
prefix, uses a validated current-step fallback, and commits a higher tread
only with a feasible whole forecast. Relaxation toward the original pose is
limited to settled flat support. The six-case check is running.

No runtime API, snapshot schema, clip, fixture, existing assertion or image
has changed in this continuation. These controls must pass the full causal
gate before integration, and the original runtime finding remains open.

## Round 4 measured result

The final combined release test completed all six recordings: baseline
equivalence passed and trajectory feasibility failed, exit 101. Its log is
`.orchestration/tasks/trajectory-round4-final.log`. Three search/refinement
passes were attempted on each failing stair recording, retaining every
assertion. Results after the last refinement are:

| Terrain | Height (m) | Sole error (m) | Absolute motion (m/tick) | Correction motion (m/tick) | First violation |
| --- | ---: | ---: | ---: | ---: | --- |
| Slope | 1.4 | 0.029921 | 0.065341 | 0.029887 | None |
| Slope | 1.8 | 0.029999 | 0.083966 | 0.029959 | None |
| Slope | 2.1 | 0.029997 | 0.098497 | 0.029992 | None |
| Stairs | 1.4 | 0.029924 | 0.071577 | 0.029901 | None |
| Stairs | 1.8 | 0.030197 | 0.090600 | 0.030064 | 391, foot_r, correction |
| Stairs | 2.1 | 0.059688 | 0.116424 | 0.045205 | 178, calf_l, correction |

All final reach residuals were below 2e-16 m. The normal stair case's largest
correction is at tick 395, `ball_r`; the tall case's is at 322, `calf_l`.
The normal case's last two refinements are numerically identical. The tall
case remains well outside both contact and correction limits.

The conflict in these candidates is preparing the newly planted leg while
the other leg retains a lower tread near full extension. Supported weight
easing alone does not address it. In the fixed-tread normal candidate at
394, the rear foot remains on the 1.375 m tread while the other approaches
the 1.625 m tread, with 0.260233 m pelvis lowering and a rear-leg flex angle
of 0.046655 radians. Changing lowering helps one reach constraint while
changing the other leg's correction. A smoothing candidate that steps outside
the tread by micrometres also loses an entire riser's support; the independent
final physics check rejects it. Interior polishing removes that artifact but
does not satisfy the remaining limits.

No complete admissible trajectory was found. The necessary support-height
interval check finds no immediate contradiction, and the nonlinear searches
do not prove impossibility. A next attempt needs a more reliable constrained
trajectory solve, including discrete landing support, rather than another
easing/reserve/softness grid. This result provides no basis for changing SPEC
5.15 or permitting simulation bone evaluation. Runtime code, schema, clips,
scripts, images and the original acceptance tests were not changed in this
round.
