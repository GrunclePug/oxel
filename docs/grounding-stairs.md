# Stair contact planning (WP-0082)

The current runtime passes the complete 51-case physical gate at all three
heights, both in release and in the standard test profile. Full workspace
targets and doc tests pass, including all 30 short-release CLI runs with exact
paired dump comparisons, original goldens and saved continuations. All affected
images have been inspected. Historical tables identify earlier candidates;
the latest status is in [WP-0082](plan/wp/WP-0082-grounded-feet-on-stairs.md).

## Incoming runtime

The merged WP-0057 implementation uses conventional grounding. Its historical
162.843 mm tall-body stair correction belongs to an older runtime. Before
changing runtime code, the complete original hall fixture measured:

| Height m | Sole error m | Absolute motion m/tick | Correction motion m/tick | Worst correction |
| --- | ---: | ---: | ---: | --- |
| 1.4 | 0.025000 | 0.159613 | 0.131471 | 305, calf_l |
| 1.8 | 0.025000 | 0.184235 | 0.208753 | 178, calf_l |
| 2.1 | 0.025000 | 0.211857 | 0.164764 | 301, calf_r |

These pre-change measurements used the complete hall collision blueprint at
the origin, capsule spawn `(0, 0.03, -3.5)`, yaw PI, 60 ticks idle, walking
except the pause at 240..299, restart at 300, and `120 + floor(420 / scale)`
frames. Capsule dimensions and walking speed scale by height / 1.8. Every
bone contributes to motion maxima after the original 30-tick settling period;
support is queried beneath the actual final posed ball. No fixture, asset,
controller or reference image changed while recording the baseline.

The incoming ignored correction test printed its maximum without asserting
the 30 mm bound. The active regression now checks all three original bounds
at all sizes through the real runtime controller and `apply_ground`:

```sh
cargo test --release -p oxel-demo --test grounding stair_correction_does_not_pop -- --nocapture
```

## Causal runtime

`Walker::prepare_stair_ground` receives current animation clocks, current
requested movement, physics and saved `StairHistory`, and returns the chosen
animation state alongside its contacts. `probe_stair_ground` retains fixed
clocks for lower-level callers. Neither has access to an
input recording or subsequent frames. Its geometry bank is composed at build
time: all walk phases, every integer tick of both eight-tick fades and a
validated constant idle leg. Simulation only indexes these tables.

The controller forecast assumes the current input continues. It ends after
both feet's next complete stance; a third gait cycle of probes measures any
later partial stance through its own release. Every planted interval has a
single tread. Higher candidate treads are tried before planting, retaining a
previously feasible preparation first. Occupied treads cannot switch until
lift. Clip changes discard unoccupied preparation.

Supported preparation ends at a predicted loss of support beneath the body,
including hypothetical input branches. A tread constraint does not continue
into a predicted fall beyond the deck. The current sample is always built
and validated, even if the very next forecast sample has no support. All
current supported poses retain the same physical bounds.

An authored marker crossing the deck edge does not by itself release a
planted contact: pelvis displacement can still place the corrected sole on
the deck. Occupied support remains until the clip's actual lift. When an
authored probe misses, preparation can also use a measured conservative
patch beneath the grounded body, constraining the corrected sole inside it.
The small-body nine-frame pause reproduced a raw marker at z=8.083581 m
while the corrected sole still hit the deck at z=7.933419 m. Disabling that
contact produced 38.999 mm sole error at tick 677. The support-model fix alone
passed at 29.499/89.966/29.503 mm sole/absolute/correction maxima through the
full supported deck and subsequent fall. The complete solver's matrix is
the final acceptance gate.

Forecasts also prepare for the other possible next input: a stop while
walking, or a return to the preserved walk during an interrupted stop fade.
Exact fade geometry and the corresponding capsule rollout give necessary
Euclidean bounds on the current sole response. Every later planted sample
must remain reachable on the same occupied tread within `elapsed * 29.5 mm`
of correction travel. A hypothetical lift ends that occupied interval; the
first subsequent landing may choose among real probed treads. These are
speculative viability constraints. If they reject an otherwise feasible
nominal trajectory, a separate nominal solve and independent current physical
check prevent that hypothetical failure from invalidating current contacts.

The nonlinear correction solve retains vector motion balls in its convex
subproblems, using a banded Cholesky factor and deterministic splitting. This
avoids the zero gradient of a scalar norm at zero motion. It independently
checks the final nonlinear current prefix before publishing contacts. A
rejected forecast starts contact re-preparation before its current prefix
becomes infeasible. Occupied treads keep their measured conservative bounds;
recovery can use their interior without the usual additional 2 mm inset,
retaining a micrometre of horizontal reconstruction clearance. The 29.5 mm
support and response guards remain unchanged. Recovery lasts until actual
lift and saves with the occupied support.

Future reach-to-tread bounds use the full Euclidean norm. A scalar minimum
over neighbouring treads can cancel opposite derivatives: the regression
supplies a 4 mm lowering witness passing every original constraint, while
the original linearization rejects it at 1.75 mm residual. A subproblem now
holds one prospective tread fixed while differentiating its scalar distance
constraint, then validates its result against the original nonlinear union.
Acceptance-tolerance ties prefer lowering. Physical motion balls remain
vector cones. All physical guards and the active-set margin are unchanged.

A fresh walk after a settled pause first tries phase zero. If its complete
forecast fails, preparation tries the remaining integer walk phases in order,
each from the same previously published response and occupied supports.
It selects the first feasible complete forecast before the fade has any
weight. This uses current input only. A reversed fade retains its returning
clip phase under `AnimState::play`; it never enters fresh-phase selection.
A rejected forecast alone does not discard a valid current pose. Saved
`applied_tick`, responses and differential states describe the last applied
correction separately from speculative warm controls and rejected candidates.

Snapshots contain lowering, fore/aft pelvis displacement, leg angles and
current contacts. The renderer applies these after sampling the clips, with
the same baked leg plane even at zero correction angles. The older shortcut
which skips zero-angle IK differs from that plane by as much as 9.963 mm at
the knee; the explicit stair flag makes that distinction part of the
snapshot. Existing conventional contacts retain the shortcut. A zero swing
weight ignores all leg controls, including stale intermediate warm controls.

The forecast cache is reused only for consecutive ticks, identical requested
travel and capsule, an exactly matching predicted current controller state,
and an unchanged collision epoch. Region probes are cached only within a
forecast, never across geometry revisions. Save data retains every warm
control, occupied support, prepared landing and differential response.

## Runtime measurements

The fixed-branch scalar candidate passes the full original script,
including standing, stair landings, pause,
restart and final deck. Bounds remain 30 mm sole error, 30 mm correction
change and 150 mm absolute motion. The solver targets 29.5 mm, retaining
0.5 mm for reconstruction error.

| Height m | Sole error mm | Absolute motion mm/tick | Correction motion mm/tick | Worst correction |
| --- | ---: | ---: | ---: | --- |
| 1.4 | 29.498 | 94.094 | 29.493 | 601, ball_l |
| 1.8 | 29.499 | 106.307 | 29.498 | 444, calf_l |
| 2.1 | 29.497 | 126.765 | 29.510 | 317, calf_l |

The physical fixture passed in 229.14 seconds. Its raw log is
`.orchestration/tasks/wp0082-branch-original.log`; these are measured posed-bone
results, rather than solver flags.

`tests/stairs.rs` plays the committed scripts through `SimRunner<Stairs<H>>`,
checks composed crossfade positions against the exact bake below 1e-10 m,
renders walking/pause/restart snapshots at 215, 285 and 328, and checks saved
continuation from 239, 247, 299 and 305. Two fresh test processes compare
dumps after landing, pause, restart and the final deck. Script lengths omit
the already-created tick-0 snapshot: 659, 539 and 479 updates respectively.

## Timing matrix

The real runtime passes all 51 cases: release frames 149, 161, 199 and 211,
each for 1, 3, 5 and 9 frames, plus a one-tick walking pulse at 215 during
the 211..219 pause, at every height. Every case measures the actual sampled
and corrected rig through the supported deck, then completes the recording
with finite falling poses. The original 30 mm sole, 150 mm absolute and
30 mm correction bounds are unchanged. No invalid publication was observed.

| Height m | Sole maximum mm | Absolute maximum mm/tick | Correction maximum mm/tick |
| --- | ---: | ---: | ---: |
| 1.4 | 29.499407 | 97.856550 | 29.503902 |
| 1.8 | 29.499995 | 116.879881 | 29.502149 |
| 2.1 | 29.499464 | 134.992983 | 29.507733 |

[The complete report](grounding-stairs-matrix.json) records each case's maxima,
ticks and bones, with no first-invalid pose. The three cohort tests passed in
3268.39 seconds; raw output is `.orchestration/tasks/wp0082-branch-matrix.log`.
The test shares identical measured prefixes within independent case groups.
Saved transitions compare complete serialized state on restoration and after
every tick through a full fade. Original-script and pinned-prefix tests also
retain their full saved continuations. No hard execution budget is claimed.

Before the scheduling split, standard `make test` completed with exit 0 in 10876.90 seconds,
including all workspace targets and doc tests. Its stair target passed
11 tests with one diagnostic ignored in 9175.93 seconds. Five CLI timings
at each height run twice, comparing every requested dump exactly: both review
controls, h/j interruptions and the walking pulse. Original-script replay also
compares two independent processes. Logs and exact completion status are
`.orchestration/tasks/wp0082-profile-durable-make-test.{log,json}`.
The approved WP-0082-A1 development profile optimizes `oxel-physics` at level 2
while retaining debug assertions and overflow checks. These long runs remain
evidence of substantial uncapped search cost; execution budgets are WP-0106.

### Test scheduling

`make test` keeps the one-frame interruption at 161 at every height, plus
the three-frame release at 149 at 1.4 and 1.8 m. They use
the complete runtime recording and the same posed-bone, publication and saved
transition assertions as the full matrix. Original-script goldens and saved
preparations, the exact crossfade audit, clock and height rejection tests
remain active. A short 1.4 m interruption is replayed by two independent test
processes and by two headless CLI processes, comparing dumps through re-entry
and the final tick.
The original golden/save checks are separate tests per height, so the test
harness can schedule them within its configured thread cap.

`make -C games/demo stairs-full` runs the ignored release matrices, the full
original-script fresh-process replay and all 30 headless CLI runs in the
release profile. The full checks preserve every original case, assertion,
bound and fixture. Subprocess workers are ignored by ordinary test discovery
and selected explicitly by their parent replay tests. The separate ignored
continued-stop audit remains an optional diagnostic.

The initial split, with both timings at all heights and the existing demo
development profile, passed 10 tests in 608.72 seconds (622.13 seconds
including compilation), under `CARGO_BUILD_JOBS=8`, `RUST_TEST_THREADS=4` and
`LP_NUM_THREADS=2`. Its output and exact exit status are in
`.orchestration/tasks/wp0082-scheduling-stairs.{log,json}`. The final selection
keeps the additional tall control in the full sweep. The demo development
profile now also uses optimization level 2, with debug assertions and overflow
checks explicitly enabled; release settings are unchanged.
The revised selection and optimized demo passed all 10 tests in 517.96 seconds
(541.26 seconds including compilation), under the same caps. That run still
had sequential golden/save heights; the final source schedules those heights
as separate tests. Evidence is
`.orchestration/tasks/wp0082-scheduling-stairs-optimized.{log,json}`.

With the final height scheduling, the default stair binary passes 12 tests
with 8 intended ignores in 421.83 seconds (7 minutes 1.83 seconds), under
those same gate caps. This includes every original golden and saved
preparation, five representative physical cases, short subprocess and CLI
replay, and the geometry/clock/height checks. The full cases and assertions
remain in the separate complete-sweep target.

The new `stairs-full` target passes all five complete-sweep tests: 51 physical
cases, the original-script fresh-process replay, and all 30 headless CLI runs
with identical paired dumps. The test binary takes 5859.74 seconds; the exact
make result is exit 0 in 5911.24 seconds including compilation, under the same
caps. Every physical maximum, tick and bone exactly matches the existing
matrix report. Logs, status and the comparison summary are
`.orchestration/tasks/wp0082-scheduling-full.{log,json}` and
`.orchestration/tasks/wp0082-scheduling-full-summary.json`. No fixture, image
or physical bound changed for this scheduling split.

Final standard `make test` passes all workspace targets and doc tests with
exit 0 in 2570.60 seconds under the gate caps. Its default stair binary is
the 421.83-second result above. The output and exact status are
`.orchestration/tasks/wp0082-scheduling-test.{log,json}`.

## Short releases and the deck edge (review R1-F1)

Before the round-2 fix, a three-frame release at input frames 149..151
reproduced the demo abort at tick 516, residual `0.02663297584013033`, in
`short_stair_releases_continue_across_the_deck` (exit 101). A five-frame
release at 199..203 was the review's second failing input. The round-2 demo
accepted independently valid current contacts despite a failed forecast,
and held its last contacts if the current solve was rejected. That retained
policy failed R2-F1 below. The current candidate retries preparation and
checks the current prefix independently. If recovery still rejects a
currently supported pose, playback reports the failure before publishing
a snapshot. Forecast rejection alone never stops playback.

Both timings run at every height, for at least sixty ticks beyond the original
script length and at least 599 frames. The test checks the sampled rig against real hall support through
the supported deck, ending at z=8, and checks finite poses while the character
continues off the edge and falls. The original 30/150/30 mm bounds apply
through the deck; falling is outside the supported-contact contract.

Historical round-2 measurements for those two controls:

| Height m | Release frames | Sole mm | Absolute motion mm | Correction motion mm |
| --- | --- | ---: | ---: | ---: |
| 1.4 | 149..151 | 29.498 | 95.303 | 29.499 |
| 1.4 | 199..203 | 29.498 | 94.462 | 29.494 |
| 1.8 | 149..151 | 29.490 | 117.451 | 29.486 |
| 1.8 | 199..203 | 29.497 | 114.170 | 29.493 |
| 2.1 | 149..151 | 29.487 | 129.803 | 29.499 |
| 2.1 | 199..203 | 29.499 | 131.979 | 29.494 |

Save/load at tick 516 gives identical later snapshots and final dumps for
all six runs. Separate headless CLI processes replay both timings at 1.8 m
and compare dumps at 515, 516, 539 and 599. The three-frame release is
committed as `games/demo/tests/scripts/stairs-18-tap.input.ron`.

## Interrupted gait audit (review R2-F1)

The round-2 retained-angle policy was invalid. Before changing it, h21
(Forward on input frames 59..160 and 162..598) first failed at simulation
tick 162 on `ball_r`, with 82.529 mm sole error. Its complete supported-run
maxima were 348.716 mm sole, 127.721 mm absolute motion and 37.141 mm
correction change. The matching j21 timings (59..210 and 220..598) first
failed at tick 227 on `ball_l`, at 153.182 mm; maxima were
221.661 / 128.283 / 66.209 mm. Both timings passed at 1.4 and 1.8 m;
the two round-2 control timings passed at every height. The full baseline
test failed with exit 101 after 417.66 seconds.

The first h21 failure was already a rejected current solve. The stationary
body left `ground.origin` unchanged, concealing that tick 162 still used
tick 161 controls. Supported current rejections lasted through tick 256
(162..256 inclusive); an origin-only trace missed their stationary first
tick. j21 rejected current controls on ticks 227..265. Current baked and sampled geometry agreed; stale controls
did not. The right foot had only 4.621 mm of forward tread clearance. Its
next authored sample retracted 32.385 mm when requested travel stopped.
The conservative patch's extra inset required 30.474 mm of correction
travel, exceeding the 29.5 mm solve guard. Using the measured interior
admits a current correction and a complete resumed trajectory.

j21 exposed a different limitation. At tick 226 the left sole was only
3.110 mm inside the 0.625 m tread. The next sampled planted marker retracts
64.963 mm while the capsule advances 24.232 mm, requiring at least
37.620 mm correction travel to remain on that actual tread. Removing an
inset cannot recover this already published state. The first infeasible
fresh-walk forecast must be repaired before publishing that prefix.

A CPU audit tested all 48 fresh walk phases from the original tick-220
state. Phase zero rejected the complete forecast with 2.085 mm residual;
phases 1..17 were feasible. The first feasible phase completed through
the deck with independent real-rig and hall-probe maxima of
29.494 / 127.591 / 29.500 mm. The h21 recovery from the original tick-161
state measured 29.499 / 127.432 / 29.500 mm. These were feasibility
experiments before runtime integration, not solver-flag acceptance alone.

Both original published prefixes are pinned in the demo fixtures. The
runtime regression continues them through the supported deck and checks
every bone, actual support, the publication clock and saved continuations.
The geometry audit covers both fade directions, every walk phase, reversal
offsets 1..8 and subsequent completion; composed points, signed flex,
segment lengths and upper axes agree below 1e-10.

The first integrated edge/phase candidate passed h21 and j21 but failed the
matrix's three-frame release at 161..163. The second stopped sample retracts
49.095 mm without capsule travel. From the old tick-161 state the two stopped
samples retract 81.480 mm: even two maximal 30 mm corrections and the existing
4.621 mm clearance leave the sole 16.860 mm beyond the actual tread edge.
No reactive correction can satisfy that prefix. The stop-viability guard
therefore changes preparation while still walking. Its isolated real-runtime
gate passed that three-frame pause through the deck and full recording at
29.496 / 131.719 / 29.482 mm. The full timing matrix remains the acceptance
gate for this structural change.

## Experiments that informed the implementation

Active tests call the runtime implementation. Ignored feasibility audits retain
pinned prefixes for diagnosing rejected preparation. These earlier outcomes
remain useful when changing contact policy. Failed runs stop at the first
violated physical bound.

* A first complete-stance candidate failed correction at small tick 300
  (35.568 mm), normal 305 (30.345 mm) and tall 178 (34.114 mm). Audits found a
  0.225 mm controller drift from approximate movement and uncovered planted
  samples outside fixed-tread intervals. Neither was a tolerance issue.
* A speculative next-tick restart while idle did not certify continued idle.
  With corrected forecasts it failed small at 324 (187.171 mm sole error,
  92.331 mm correction) and normal at 247 (33.541 mm, 83.397 mm).
* Current-input forecasting with closest treads passed small and normal,
  but tall failed at 240 (30.784 mm correction).
* Retaining a feasible closest prepared tread passed normal but failed small
  restart at 302 (35.983 mm correction).
* Preferring the highest feasible new tread passed all three full scripts.
  Retaining certified preparation and reusing exact controller suffixes then
  reduced redundant physics work.
* Scalar tangent subproblems were too slow. Preserving the actual vector
  norm balls passed all sizes. A fixed 97-control window alone did not cure
  stalls and increased p95 cost; the runtime retains stance deadlines.
* An inactive leg's stale warm angles created a redundant nonlinear
  zero-radius equality with an inconsistent affine approximation. Ignoring
  those angles exactly as the renderer does removes that false constraint;
  an inline solver test restores a nonzero warm start to catch regressions.

After that correction, serial CPU-prototype timing had normal/tall p95
0.529/0.518 ms and maxima 93.978/530.597 ms. This is evidence of occasional
solve stalls, especially a tall restart, not a hard real-time guarantee.
General grounding scheduling and strict work budgets remain WP-0106 work.
Timings never choose simulation behavior. Runtime acceptance is based on
the posed-bone checks above, not on the prototype metric alone.
