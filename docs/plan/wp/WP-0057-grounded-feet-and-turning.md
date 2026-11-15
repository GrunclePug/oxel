---
id: WP-0057
title: Plant characters' feet on slopes and turn them in place
milestone: M4
lane: bodies
status: done
depends_on: []
builder: frontier
reviewer: review
owns: [crates/oxel-anim/**, crates/oxel-core/src/anim_state.rs, crates/oxel-core/src/snapshot.rs, crates/oxel-core/tests/**, crates/oxel-render/src/**, crates/oxel-render/tests/**, crates/oxel-physics/src/walker.rs, crates/oxel-physics/tests/**, crates/oxel-tool/src/**, games/demo/**, SPEC.md, README.md, docs/**]
delegate: none
mode: single
skills: []
---

## Goal
A character standing or walking on a slope or a road's camber keeps each foot on the ground it stands on, with the pelvis lowered so the lower leg reaches, instead of one foot floating and the other sinking. A character that turns on the spot steps round instead of sliding its feet. Every game with skinned walkers gets this.

## Context
- SPEC 5.15 (animation state in the simulation, sampling in the renderer) and 10 "Gait cycles": the baked walk, run and sprint cycles plant feet on a flat plane. Nothing adapts them to the ground at runtime, so on barrow's Reach and the demo's island her feet float or sink on slopes and steps.
- **Where the correction lives.** The pose is sampled in the renderer from the snapshot, so the result depends on the snapshot only (determinism, goldens). Keep that: the simulation computes per-character ground contact data each tick (for example, for each foot, the ground height and normal under where the clip plants it, from the walker's ground probes or `Physics` ray casts against the world) and puts it in the snapshot's `Instance.skinned`; the renderer applies two-bone leg IK (thigh, calf, foot) and a pelvis offset from it after sampling and blending, then aligns the foot to the ground normal within a limit. Pick the exact split and data, and say why in the Handoff. The data must be small, serialized only when present, so existing snapshots, dumps and goldens of flat scenes stay byte-identical.
- **Smoothing.** The correction must not pop: the pelvis offset and foot targets ease over a few ticks (in the simulation, deterministically), and a foot in its swing phase blends out of the correction. Lifting a foot over a step edge must not make the knee snap.
- **Turning in place.** When the heading changes faster than a threshold while the walker is not moving (or barely), play a turn (stepping) instead of rotating the idle pose rigidly. Either generate turn clips with `oxel anims` (a left and right quarter-turn step, as text animations like the gait cycles) or drive steps procedurally; pick the simpler that looks right and say why.
- **First person.** The viewmodel arms are unaffected; the legs aren't drawn in first person.
- **Demo.** Show it: the demo's island has slopes. Add a scripted walk across a slope and a turn on the spot, with goldens.
- Rig: MPFB game-engine bones (SPEC 10). Bodies from 1.4 to 2.1 m must work.
- **Scope split (2026-11-13, owner approved).** Stairs move to WP-0082; this WP lands leg IK, slopes and turning in place. At the split, passing prototype trajectories were test-only and the runtime still failed R1-F1 at slope tick 61 (an 8.6 cm correction jump at 1.8 m). The runtime must pass every bound (3 cm planted sole, 3 cm per-tick correction motion, 15 cm absolute motion) at all three body sizes over the slope script. Stair-only scripts, goldens and checks leave this WP's acceptance: move them to WP-0082's evidence (`docs/grounding-trajectory.md` keeps the stair findings) or keep them as ignored tests that name WP-0082; don't merge stair goldens that fail the bounds.
- **Idle turning (owner ruling on R1-F2, 2026-11-13).** Camera orbit leaves an idle third-person body alone; a stepping turn plays only when the game requests a new heading (`Walker::request_turn`), as this checkout already does. Turning when she starts to walk far off her facing, and stepping in first person, are not part of this WP.

**Re-evaluation note (2026-11-12).** R1-F1 is upheld. The restored round-3 log reproduces a 0.162843 m correction jump at stair tick 345, `calf_r`, while the original contact and absolute-motion checks pass. The slope start also fails with both contact weights already at 1, so supported-weight easing alone cannot resolve the finding. Keep the existing 3 cm correction-motion regression, 3 cm planted-sole bound and 15 cm absolute-motion bound, with their current clips, scripts, fixtures, body sizes and measurement coverage unchanged.

Put a trajectory feasibility spike before further runtime integration. Prior rounds changed causal planners before establishing a complete admissible trajectory; the remaining broad grounding step encourages more of the same. In a CPU-only test harness, use the real sampled rig and physics support to construct and check a sequence of pelvis and foot targets through walk start, swing, landing, stair pause/restart and flat release. Begin with the recorded slope tick-61 and stair tick-345/347 failures, including enough preceding ticks to prepare the transition. Treat support beneath the final posed sole, the landing deadline, leg reach near full extension and correction motion as simultaneous constraints. A smoother candidate that misses a tread or lands late is still a failure. Record the first violated constraint and tick for each rejected design; do not repeat the easing, reserve or softness grids already documented in Handoff.

Test-only pose evaluation and access to the recorded sequence are permitted for this spike; they do not authorize runtime simulation bone evaluation or future-input access. Establish a feasible trajectory before implementing its causal planner with simulation-owned contact state, baked geometry and physics probes. The renderer must remain a function of the snapshot alone. Validate the resulting runtime path across both terrains and all three sizes with every assertion enabled before regenerating images. If no trajectory is found, report the specific conflicting constraints and measured evidence; failed heuristic searches alone do not establish that SPEC 5.15 must change. This revision preserves every acceptance criterion and leaves R1-F1 open.

- **Way forward for R2-F1 (decided with Sol, 2026-11-14).** Keep every accuracy bound. In this order:
  1. **Measure one walker on the stress trajectory first.** Run the player alone on the four-walker 20-degree stress path (release, `--profile`-style tick timing). If one walker alone exceeds the 2.0 ms tick budget at p95 there, the planner itself must get cheaper before anything else; report that with the numbers rather than going on to step 2.
  2. **Grounding level of detail.** The full contact planner runs only for the player and the N nearest walkers within a range (N and range set by the game, sensible defaults), with a per-tick planner budget counted in deterministic work units, never elapsed time. Every other walker gets the cheap `probe_ground` correction. Selection uses simulation positions and a simulation-owned focus only (squared distance, ties broken by `EntityKey`), never renderer visibility or interpolated camera state. Use hysteresis on promotion and demotion. Persist the policy configuration, hysteresis, transition progress, contact history and any scheduling state, so a save mid-transition continues identically.
  3. **Transitions.** Blend between planner and fallback corrections so nothing pops, and check feasibility: an infeasible or non-finite plan falls back gracefully (no panic in simulation code), and grounding is skipped or faded while the walker isn't `Walking`/`Wading` (R2-F2, R2-F4).
  4. **R2-F3:** finish the remainder of a turn chain whatever its size, and keep a new gameplay heading requested during a turn as the next target.
  5. **R2-F5** (moving the sole/leg-reach bake into `oxel-anim` so any game can call it) is a follow-up WP, not this one.
  SPEC 5.15: state that exact foot placement applies to planned walkers and the rest use the cheap correction (this narrows the guarantee, decided with Sol under the owner's standing instruction).

**Re-evaluation note (2026-11-14).** R2-F1 is upheld by criterion 7. The restored-source log (`.orchestration/tasks/grounding-round6-restored.log`) shows two passing all-size accuracy tests and a failing single-walker timing test: 19.812943 ms p95 against 2.0 ms. Sole, correction and absolute-motion maxima remain 0.027096 / 0.028323 / 0.113658 m. The easier island's 1.123 ms p95 does not close this finding. No user decision or necessary spec change has been established. The first gate orders the work: a failure requires planner cost reduction before LOD, not another decision about whether that reduction is authorized.

Put an instrumented CPU-only performance and feasibility spike before further runtime integration. The broad remaining step, "Pass the single-walker release stress gate", has led to repeated solver grids without a measured explanation of the slow ticks. Use these smaller steps:

1. Diagnose the unchanged 240-tick single-walker stress path. Record slow tick numbers and animation phases, time spent in forecasting, constraint construction, QP and line search, and deterministic counts of outer iterations, inner sweeps and trial evaluations. Record initial/final nonlinear residuals, inner QP residuals, exit reasons and the worst constraint's type and forecast tick. Capture the inputs and previous response for a representative slow window so the solver can be reproduced separately from physics. Timing is test instrumentation only and never controls simulation state; run timing serially without concurrent builds or accuracy tests.
2. Determine whether the tail comes from expensive iterations, poor conditioning, stalled/infeasible forecasts or invalidated preparation. Both QP and final nonlinear residuals are currently discarded by their callers; passing current-pose accuracy alone does not establish forecast feasibility. Check the recorded movement-model error as part of this diagnosis: observed travel drifts 0.046900639 m over 16 ticks, while requested travel matches within 1 nanometre. Requested-motion warm starts already failed timing, so this correction alone is not a demonstrated solution.
3. Prototype a structural change justified by that diagnosis, with deterministic work accounting and explicit feasibility checks. Explain which measured cost it removes, then check the complete causal sequence, including startup and restart, with the real posed-rig assertions at all three sizes. Do not repeat the documented iteration-cap, tolerance, projection or seed-only warm-start grids without a newly isolated defect. Captured inputs and pose evaluation remain test-only; runtime still uses current simulation state, baked geometry and physics, with renderer-only bone evaluation. Any retained planner history must survive save/load.
4. Require the unchanged full single-walker release timing guard and both all-size accuracy scripts to pass on the same candidate before proceeding to LOD or refreshing images. An isolated solver benchmark is diagnostic, not a replacement for this gate. Routing the player to the cheap fallback cannot satisfy planned-walker accuracy. Then complete the existing LOD, transition, turn and verification work, including criterion 7's full island run with the player plus at least four walkers; the standalone four-walker guard does not replace it. Preserve every acceptance criterion, fixture and bound.

**Four-walker guard (2026-11-14 15:48, coordinator, on review 3's note).** `four_walkers_budgeted_grounding_cost` stays as evidence, not acceptance (criterion 7 names the single walker on the stress path and the island with several walkers, which both pass with margin). Make it assert its 2 ms p95 only when a fresh quiet preflight passes (`games/demo/tools/quiet_profile.py`-style load and CPU check, or an explicit env flag the coordinator sets in a quiet window); otherwise print the measurement with the load and skip the assertion, so `make -C games/demo grounding-budget` doesn't fail on a busy machine.

**R3-F3 (2026-11-14 16:35, coordinator, on review 4's note).** Charge the fixed-size transition projection to the per-tick planner work budget (in the same deterministic work units), since the R4-F1 fix touches it anyway; don't leave it outside the budget. If charging it pushes a measured case over budget, report the numbers rather than shrinking the projection silently.

**Re-evaluation note (2026-11-14).** R4-F1 is upheld. The WP supports the reviewer: cancelling a supported slope turn by walking is an existing gameplay path, and criterion 8 requires the same contact and motion bounds through its return to planning. The review records 0.082455 m correction motion at tall-body tick 267, contacts frozen from tick 252 through 419, and `ground_lod` stuck at progress 32. R3-F1 remains resolved for completed turns; R4-F1 exposes the same class of transition defect on interruption. The broad transition step needs a shared recovery contract before another runtime patch. R3-F3 remains a non-blocking finding; the coordinator's instruction above to charge transition projection work still applies.

Use one deterministic transition/recovery contract for planned, cheap and turn contacts:

1. **History describes the published correction.** Reconstruct each candidate, including reused previous controls, with the current baked clip/crossfade geometry, body transform, foot yaw and tilt. Compare its response with the last actually published correction, and advance response and differential-motion history from the output that is actually emitted. Retaining old angles or a byte-identical `GroundPose` does not preserve correction when the authored clip advances. An unvalidated `return previous` is not a safe failure path, and speculative planner history must not become applied history.
2. **Recovery makes bounded progress.** A failed interpolation or projection enters explicit recovery with a finite, deterministic tick deadline; it must not repeatedly compare against stale response or remain at `Some(32)` indefinitely. Establish and document that deadline in the spike below. In the cancellation fixtures, a selected, supported walker must return to feasible planning (`ground_lod` cleared and a valid current planner prefix) during resumed walking, and continue correctly through the remaining walk and idle ticks. Clearing transition state, reporting feasibility, or staying on cheap correction alone does not demonstrate recovery.
3. **Safety and recovery hold together.** Keep the existing 3 cm planted-sole, 3 cm correction-motion and 15 cm absolute-motion assertions throughout the supported cancellation sequence, including the recovery interval. Measure support under the final posed sole, not just its target. A fade to cheap or neutral correction is acceptable only if these checks still pass; a timeout cannot excuse lost contact or a jump. Retain the existing planted-turn drift checks and every completed-turn, slope, flat-pin and mode-transition regression.
4. **Recovery survives saves.** Persist any recovery deadline, progress, chosen target and contact/preparation history needed for an identical continuation. Save immediately before cancellation, during a rejected update/recovery, and during return to planning; restored runs must match every subsequent tick. Runtime still uses current simulation state, baked geometry and physics, with bone evaluation confined to the renderer and test harness.

Put a CPU-only cancellation/recovery feasibility spike before runtime changes. Start with the 2.1 m, -90 degree turn requested at tick 200 and walking resumed at tick 245, including the preceding walk at ticks 60..150. Trace published contacts, reconstructed current response, stored history, feasibility residuals and transition state around ticks 245..281 and through the original 420-tick continuation. Identify the first failed invariant and constraint before changing the recovery mechanism. Demonstrate a supported, motion-bounded causal recovery with the real sampled rig and physics; a smoother trace that floats a planted sole is rejected. Test-only recording and pose evaluation do not authorize future input or bones in runtime simulation.

Then exercise cancellation offsets `k = 5..59` after tick 200, both signs of 90 and 180 degrees, at 1.4, 1.8 and 2.1 m, without shortening the continuation or suppressing any bound. Include the reported k=5/45/59 failures, explicit recovery-deadline assertions and saved continuations. Diagnose history/geometry consistency and reach/support feasibility rather than repeating blend-rate or projection-iteration grids. Integrate only the demonstrated causal recovery, rerun the original and expanded accuracy suites together, then criterion 7's unchanged timing gates serially. Refresh images only if their inputs changed and only after those gates pass. Complete the final uninterrupted `make test` and WPO verification after the runtime fix. Every acceptance criterion, fixture and scope boundary remains unchanged; R4-F1 stays open until the builder supplies that evidence.

**Re-evaluation note (2026-11-14).** R4-F1 remains upheld after round 8. The restored-source hashes match the recorded failing run: correction 0.082455447 m, first lost support at tick 245, and no recovery by tick 419. The last rejected candidate still fails tall negative k=27 at tick 233 (sole 0.031950959 m, correction maximum 0.031195208 m); completing turns and clearing `ground_lod` do not close it. The experiment-stop rule was correctly followed. No evidence establishes a necessary user decision or SPEC change. Refine the recovery spike into the following gates before another runtime patch.

1. **Validate the response model before tuning the solver.** The earlier `grounding-cancellation-cold-diagnosis.log` records actual ball correction minus stored baked response growing to 0.008710021 m in vector norm at tick 227, left foot, during the tall k=23 restart crossfade. Its vertical component is only 0.000879315 m; do not mistake vector disagreement for vertical support error. The 21 nm capsule-rollout audit validates movement, not pose reconstruction. Reproduce this window separately from physics and compare baked predictions with the actual sampled rig for root, knee, ankle and ball, including crossfade, yaw and tilt. Distinguish a model error from solver residual, stale publication history and forecast invalidation. Audit the final k=27 candidate too; the earlier trace does not establish that every candidate has the same error.
2. **Make the precision allowance explicit for each measured constraint.** For correction vectors, write actual correction as `c_t = predicted_t + error_t`: the relevant uncertainty is the consecutive-tick error difference, not only each tick's position error. Support uncertainty is the error projected into the final world-space support-height residual, including horizontal displacement on the slope. Bound the knee metric's error separately and constrain ankle motion explicitly while foot yaw/tilt changes. Demonstrate that predicted motion/support plus these measured uncertainty bounds fits inside the unchanged 30/30/150 mm assertions at every size. The documented 28 mm prefix guard is justified only where its reserved 2 mm covers the corresponding error. Correct the bake/interpolation/reconstruction or preparation where it does not; another internal-guard grid is not a substitute. Runtime still uses baked scalar geometry, never sampled bones.
3. **Establish a feasible continuation, not only a valid current pose.** At tall k=23 cancellation tick 223 the rejected forecast already violates sole motion at offset 5 by 0.001060941 m; the violation reaches offset 0 at tick 228. Use the validated model and an independent exact-rig CPU reference to establish a complete supported return through these windows and the k=27 failure. A reference search may use recorded future samples only in the test harness. If a return cannot be found with the recorded turn controls fixed, include the preceding procedural turn controls in the feasibility spike: determine whether the turn must preserve room for cancellation before movement arrives. Preserve the original heading request, cancellation tick, movement, clips, planted-turn drift and full continuation; do not postpone movement or relax a bound. A failed search is not an infeasibility proof.
4. **Carry a validated continuation through causal recovery.** For the selected, supported cancellation fixtures, publishing a recovery prefix must retain a feasible continuation under the current causal movement/heading forecast to valid planning within the existing 60-tick regression deadline. Revalidate that continuation when clip/crossfade, movement, heading, yaw/tilt or support changes. A failed new solve may reuse a shifted continuation only after checking it with current geometry and published history. A knowingly infeasible suffix, a current-prefix success flag, or an unchecked previous pose is not a recovery certificate for these fixtures. If the first cancelled state has no demonstrated return, repair the procedural turn's preparation rather than repeatedly publishing prefixes that exhaust the remaining room. Keep applied history separate from speculative controls and save the continuation, validity inputs, progress and deadline needed for identical restoration. This tightens the cancellation recovery contract; it does not require every speculative seed in unrelated ordinary walking to be feasible.
5. **Prove the causal and budgeted paths before integration.** First pass the isolated model audit and difficult cancellations, then all 660 size/sign/offset combinations through tick 419, the original 36 completed turns, unchanged slope/restart/LOD regressions and saved continuations. Record current and continuation residuals separately, the first invalidation, recovery tick and deterministic work. The last candidate's 2,079-unit peak is not evidence for the default 128-unit policy: also exercise recovery with the real policy requests and charge transition projection as already directed by the coordinator. If the accounted work exceeds the available budget, report the case and reduce structural cost or prepare across ticks; do not silently enlarge the budget or shorten projection. Only then integrate, run criterion 7's unchanged timing gates serially, refresh affected evidence and complete the final uninterrupted `make test` and WPO verification. Every acceptance criterion and scope boundary remains unchanged; R4-F1 stays open.

**Way out of the research loop (2026-11-14 19:15, decided with Sol under the owner's standing instruction; supersedes earlier budget wording).** Round 9's causal candidate passes all 660 cancellations with unrestricted work (peak 372 units), so the 128-unit cap is challenged before the planner is dropped. **One final bounded round (about four hours of implementation work), option A:**
- SPEC 5.15's shared default planner budget becomes **1,024 deterministic work units per tick**, still for the player plus one nearest walker. Charge preparation, projection and every solver operation; no borrowing and no uncounted work.
- Keep criteria 1-8, every fixture, the 30 / 30 / 150 mm bounds, save/load equality and the 60-tick recovery deadline. Extend criterion 7's 2 ms p95 tick gate to cancellation recovery, including simultaneous cancellation by both selected walkers; report p99, maximum and work peaks separately.
- Integrate the demonstrated precision bake and the causal recovery contract; run the complete matrix under real policy requests, then measure release stress, island and cancellation timing serially. No solver redesigns and no parameter grids. If every gate passes, finish verification, inspect renders, and R4-F1 closes on runtime evidence.
**If any gate fails, switch to option C in the same WP without another decision:** end planner research on this critical path (it becomes a later WP, with the evidence kept), and implement conventional grounding: per-foot support probes, two-bone IK, an eased pelvis offset and swing blend-out. Keep 3 cm planted contact, the 15 cm absolute-motion bound, determinism and the tick-time gate. Replace criterion 3's per-tick correction limit with a fixed eight-tick transition blend, recorded correction maxima, and inspected playback at native resolution showing no visible snap; remove the planner-specific requirements. Turning in place and the camera-orbit ruling stay.

**Option C active (round 10, 2026-11-14).** The final planner attempt failed the completed-turn feasibility gate: explicit rejection of an infeasible transition produced 172.006 mm correction, 169.275 mm absolute motion and 110.338 mm planted drift at the small-body tick 180. The approved automatic fallback therefore supersedes the earlier planner-specific requirements, including the 30 mm correction-motion limit, planner recovery certificates/deadline and detail-policy selection. Keep every original input, size, slope, contact/absolute-motion bound, turn drift check and saved continuation. Conventional grounding uses a fixed eight-tick transition blend; correction maxima and inspected native-resolution playback replace the correction-motion assertion. Historical notes, reviews and source evidence below remain intact.

## Deliverables
- Ground contact data in the simulation and snapshot; runtime leg IK, pelvis offset and foot alignment in the renderer.
- Turn-in-place clips or procedural steps, chosen from the walker's state.
- Unit tests for the IK solve; a demo script and goldens; SPEC 5.15 and 10 updates; README if usage changes.

## Steps
- [x] Decide simulation-owned contacts and renderer-only pose evaluation; preserve optional snapshot data.
- [x] Retain planner feasibility, precision and cost evidence; execute the approved fallback after option A fails.
- [x] Implement conventional support probes, two-bone IK, eased pelvis lowering, foot alignment and swing release.
- [x] Implement and test fixed eight-tick gait, turn and mode transitions with saved continuation.
- [x] Pass all original slope and restart scripts, 36 completed turns and 660 cancellations at every size, keeping 3 cm planted contact and 15 cm absolute motion; record correction maxima.
- [x] Pass the unchanged release single-walker and full five-character island timing gates, plus simultaneous cancellation timing, serially.
- [x] Inspect native-resolution playback and affected goldens; preserve flat dump and image pins and fresh-process replay.
- [x] Update SPEC, README, Try it, performance evidence and Handoff.
- [x] Complete one uninterrupted make test, release build and WPO verification.

## Acceptance criteria
1. Unit tests: the two-bone solve reaches a target within 1 mm when reachable, keeps the knee in the leg's plane and bends it forward, and clamps (straight leg toward the target) when out of reach; the pelvis offset lowers the body by exactly what the lower foot needs, up to a stated limit.
2. On a 20° slope, standing and walking, each planted foot's sole stays within 3 cm of the ground (a headless test measures the posed foot bones against the ground under them over a scripted walk).
3. Over the scripted slope walk at all three body sizes, no posed bone moves more than 15 cm per tick. Grounding/gait/turn/mode transitions blend over exactly eight ticks, save and restore identically, record correction-motion maxima and show no visible snap in inspected native-resolution playback.
4. Turning on the spot by 90° or more plays a turn, and the feet don't slide more than 5 cm while planted (a test shows it).
5. Every existing golden and pinned dump of flat ground is byte-identical; any changed golden is named in the Handoff with why, and was inspected.
6. Run and replay are deterministic (dumps identical across two runs and a fresh process). `make lint` and `make test` pass.
7. Tick cost (release, quiet machine): the player alone on the unchanged 20-degree stress path, the full island with the player plus at least four walkers on slopes, and simultaneous cancellation recovery by two walkers hold tick p95 within 2.0 ms. Record before/after, p99 and maximum in docs/performance.md.
8. Fixed-transition tests cover gait changes, completed and cancelled turns, inactive modes and saves before/during/after a transition. Preserve every original size/sign/k=5..59 cancellation fixture through tick 419, with 3 cm planted support and 15 cm absolute motion throughout; transitions complete in eight ticks and never freeze published contacts.

## Verify
```
make lint
make test
make build
```

## Out of scope
- Stairs (WP-0082), jumping and climbing (WP-0058), hand IK, look-at for the head, ragdolls.
- Any game's content.

## Progress log
- 2026-11-12 17:28 [runner] round 1 started for builder code-hard
- 2026-11-12 17:32 [builder gpt-sol-high] Added optional snapshot ground contacts, deterministic bounded contact easing API, renderer IK hook, and analytic solver tests. Three focused solver tests pass; integration and acceptance evidence remain.
- 2026-11-12 17:34 [builder gpt-sol-high] Integrated build-time sole marker tables and runtime contact sampling in the gallery and island. Simulation interpolates marker positions only; renderer owns bone solving. Actual MPFB rig reaches asymmetric contacts within 1 mm; flat/slope/support-loss physics test passes.
- 2026-11-12 17:37 [builder gpt-sol-high] Procedural quarter turns now preserve planted contact targets within 5 cm in the physics test. Animation and physics unit suites pass. Dynamic slope acceptance test currently fails at 11.1 cm sole error; diagnosing contact reach and swing transitions before proceeding to stairs and captures.
- 2026-11-12 17:41 [builder gpt-sol-high] Checkpoint: slope acceptance passes at 0.005501 m sole error and 0.149266 m per-tick bone displacement. Real hall-stair test fails at 0.274954 m sole error despite traversal. Detailed continuation notes, remaining criteria and reproducible commands are in Handoff; verification has not run.
- 2026-11-12 17:41 [runner] builder session ran on gpt-sol-high
- 2026-11-12 17:41 [runner] builder session handed off (it handed off on its own); round not counted; a fresh session continues from its handoff
- 2026-11-12 17:41 [runner] round 1 started for builder code-hard
- 2026-11-12 17:44 [builder gpt-sol-high] Confirmed excessive center clearance as one stair error source and capped it at the controller skin. Experiments show instant stance correction reduces sole error but produces 34 cm bone jumps, so that experiment was discarded. Remaining stair work requires terrain-aware swing placement and body-relative easing; proceeding with turn coverage and marker-path verification.
- 2026-11-12 17:45 [builder gpt-sol-high] Extended procedural turning to chained quarter turns after a 180 degree look change. New posed MPFB bone test passes both signs of 90 and 180 degrees with maximum planted drift 0.003743 m. Terrain measurements now exercise generated sole-marker tables; crossfade discrepancy is under investigation.
- 2026-11-12 17:48 [builder gpt-sol-high] Fixed nonlinear marker versus bone crossfade height: renderer applies the terrain offset to the actual sampled sole height. Baked-marker slope now passes at 0.005026 m sole error and 0.147040 m maximum bone displacement. Added scaled MPFB rig regression at 1.4, 1.8 and 2.1 m; animation suite 16 passed and one ignored, physics 62 passed. Hall stair remains failing at 0.148412 m error and 0.154425 m motion.
- 2026-11-12 17:50 [builder gpt-sol-high] Existing skinned-body lavapipe goldens all pass, eight tests. Running a 24-point grid of world-height target easing, pelvis easing and lowering limit against the unchanged 3 cm sole and 15 cm motion bounds. Existing gallery tour compatibility test is also running.
- 2026-11-12 17:52 [builder gpt-sol-high] The concurrent gallery compatibility run is invalid: the parameter sweep rebuilt its executable between the two fresh processes, so their dumps differed across different builds. No determinism conclusion is drawn; rerun after the sweep with a fixed executable. Added quarter-turn render captures and a gallery turn script while the grid proceeds.
- 2026-11-12 17:56 [builder gpt-sol-high] Completed 24-point grid: no combination satisfies both foot and motion bounds. Added and inspected three ground-turn goldens, which pass. Current world-height easing gives slope error below 1 mm and 0.147040 m motion; stairs remain failing at 0.105000 m and 0.160195 m. Discarded stance-lock prototype because its release caused a 0.374811 m jump. Added world-elevation regression, SPEC notes and turn script. Final scoped checks and fixed-build gallery compatibility are running.
- 2026-11-12 18:00 [builder gpt-sol-high] Fixed first-person dump compatibility by clearing unused contact data when legs are not drawn. New GPU-free gallery test matches the unchanged pinned palette dump exactly. The fixed-build full tour had already proved fresh-process dump equality before this fix; rerunning now to reach image comparisons. Final scoped lint passed previously, and rerun after the first-person fix is in progress.
- 2026-11-12 18:03 [builder gpt-sol-high] Fixed-build gallery tour now proves fresh-process dump and screenshot equality and matches the unchanged pinned and golden dumps. Image comparisons fail for tour-359, 400, 539, 580, 600, 604 and 640; all actuals inspected and no existing goldens changed. First frames show lowered pelvis and altered shadows, 539 shows turning, later gait differences need flat compatibility diagnosis. Added carried-light alignment risk to Handoff. Stairs and full acceptance remain incomplete; verify not run.
- 2026-11-12 18:03 [runner] settled a builder session that outlived its runner (gpt-sol-high): ok
- 2026-11-12 18:03 [runner] the previous runner stopped mid-build; that round is not counted (0 rounds so far)
- 2026-11-12 18:03 [runner] round 1 started for builder code-hard
- 2026-11-12 18:04 [runner] recovery report: the runner stopped while it was writing; 14 files written, 0 deleted since 17:41; 0 of 3 Verify commands fail
- 2026-11-12 18:05 [builder gpt-sol-high] Reproduced the stair failure at tick 195: a planted marker crosses a riser while world target height still lags by 10.5 cm. Implementing stance anchors with bounded swing release rather than another easing parameter sweep.
- 2026-11-12 18:07 [builder gpt-sol-high] Stance anchors reduce stair sole error to 2.01 cm, meeting the contact bound. Remaining motion failures identify premature contact removal on flat exits and partial IK rotation blending. Fixing those paths; slope locking is disabled because continuous support normals already provide smooth targets.
- 2026-11-12 18:10 [builder gpt-sol-high] Corrected flat-exit contact removal to include horizontal target displacement, preserving anchors until they release. Complete-leg rotation blending is now explicit. Release-curve sweep is running; the prior zero-weight reset was invalid because one baked foot never reaches zero weight.
- 2026-11-12 18:11 [builder gpt-sol-high] Terrain acceptance now passes unchanged bounds: slope error 0.021327 m and motion 0.147040 m; hall stairs error 0.025000 m and motion 0.136367 m. Twelve release-curve variants alone failed; a stance fade spanning the whole lift resolved the discontinuity. Checking regressions and remaining renderer reach compensation.
- 2026-11-12 18:14 [builder gpt-sol-high] Removed renderer-only reach lowering. Build-time hip, ankle and segment-length tables now drive deterministic eased reach lowering in simulation; carried light subtracts the same offset. Terrain tests pass: slope 0.025576 m error and 0.127780 m motion; stairs 0.025000 m and 0.136367 m. Continuing coverage, captures and compatibility.
- 2026-11-12 18:16 [builder gpt-sol-high] Scaled terrain coverage now passes at 1.4, 1.8 and 2.1 m with stride-matched movement. Worst measured sole error is 0.029631 m and motion 0.149071 m. Fixed skin clearance conversion for scaled instances; the small-body test caught unwanted flat-floor contacts. Full five-test grounding suite previously passed including turn goldens and pinned dump.
- 2026-11-12 18:22 [builder gpt-sol-high] Flat compatibility diagnosis: tour 359 straddles the 20 cm dais and 400 descends it; 539 is a procedural turn. Later flat tour frames must omit ground data. Clearance and release regressions now cover this; release-after-flat changes temporarily regressed stairs and are under focused test. No existing goldens changed.
- 2026-11-12 18:24 [builder gpt-sol-high] Fixed-build gallery tour proves fresh-process dump and screenshot equality, pinned dump equality and unchanged flat gait goldens 580/600/604/640. Only 359 (dais edge), 400 (descent), and 539 (turn) differ; all three actual images inspected. Standing-pause traversal exposed reach-cap saturation after restart, now checking 40/45/50/60 cm caps against all sizes.
- 2026-11-12 18:27 [builder gpt-sol-high] Standing-pause traversal passes all sizes with the measured 60 cm reach cap; 40/45/50 cm failed reach, while motion remains below 15 cm. Added and inspected five slope/stair captures, including idle and restart extension. Fresh-process turn dumps and images match. Expanded turn measurement to ankle and ball, adding foot yaw retention to prevent heel rotation while planted.
- 2026-11-12 18:29 [builder gpt-sol-high] Simulation-owned grounding, reach and light alignment implemented and measured across body sizes, slope, stairs, standing and restart. Added inspected terrain goldens and footprint-preserving turn yaw. Flat tour goldens remain unchanged; inspected and updated only dais/descent/turn frames 359/400/539.
- 2026-11-12 18:31 [builder gpt-sol-high] Turning now preserves ankle, ball and planted yaw; quarter and half turns, movement interruption and save/load continuation pass. Interruption motion stays below its stated 20 cm bound, with the terrain walk retaining 15 cm.
- 2026-11-12 18:31 [builder gpt-sol-high] Scripted slope and real hall stair traversal includes standing and restart at all supported body sizes. Five terrain and three turn goldens inspected. Gallery compatibility retains original flat gait images and dump pins, with only three justified images updated.
- 2026-11-12 18:31 [builder gpt-sol-high] Updated SPEC 5.15 and 10, README, Try it and Handoff with the final split, limits, measurements, changed images and verification details. Added release build to Verify.
- 2026-11-12 18:33 [builder gpt-sol-high] WPO verify passed and set review: make lint, make build, fmt check and workspace clippy passed. Its output did not include make test despite the Verify block, so running make test explicitly before handoff.
- 2026-11-12 18:33 [builder gpt-sol-high] Explicit make test caught the new hand displacement regression in oxel-anim; WPO round verification omitted workspace tests. Investigating rig hierarchy before accepting carried-light alignment. No test bound changed.
- 2026-11-12 18:34 [builder gpt-sol-high] Fixed exact hand lowering under imported root scale by applying the full inverse parent transform. The new exact hand-offset regression now passes without relaxing its tolerance. Re-running explicit workspace tests; final WPO verify will be repeated after any fixes.
- 2026-11-12 18:39 [builder gpt-sol-high] Added an explicit clamp after world-height pelvis easing plus regressions for capsule rises at the maximum lowering and descents at zero. This keeps stored lowering equal to the value the renderer uses, including light alignment. Current full workspace run uses its fixed executable; final focused checks and verify will cover this invariant fix afterward.
- 2026-11-12 18:43 [builder gpt-sol-high] Full workspace headless tests passed (9 tests), then the existing island replay failed its pre-grounding golden dump. Preserved the unchanged original island dump as a separate pin; adding a comparison with only optional ground contacts cleared, before updating nonflat island evidence.
- 2026-11-12 18:47 [builder gpt-sol-high] Island fresh-process dumps and images match each other. Its legacy-state pin comparison passes after clearing only new contacts; the sole dump difference is optional ground data. Inspected and updated nonflat island frames 0240/0420/0780/1200 and the contact-bearing final dump. Original baseline remains pinned separately.
- 2026-11-12 18:48 [builder gpt-sol-high] Final scoped grounding suite passes all eight tests after root-scale and lowering-bound fixes; worst terrain motion is now 0.149031 m/tick. Island replay passes both its new contact-bearing golden and the original-state pin. Starting the complete workspace test run again with all fixes and inspected evidence in place.
- 2026-11-12 19:10 [builder gpt-sol-high] The final make test process was terminated with exit 143 during the last preview golden test, after all preceding suites passed; the log contains no assertion failure. Running unfinished targets separately rather than claiming a complete make test pass.
- 2026-11-12 19:12 [builder gpt-sol-high] Workspace documentation tests passed. The only unfinished all-targets check after the exit-143 termination is previews_match_goldens, now running separately against the same committed references.
- 2026-11-12 19:15 [builder gpt-sol-high] All workspace test targets and doctests have completed across split runs. Full make test ended with exit 143 during its last preview test; that remaining test passed separately in 142.49 s. Final handoff records the termination accurately. Repeating WPO verify for the final tree.
- 2026-11-12 19:19 [builder gpt-sol-high] Final WPO verify passed after all fixes: make lint, make build, formatting check and workspace clippy. All workspace test targets and doctests completed across split runs; the full make test termination (143) and separately passing last preview check are explicitly recorded. Status remains review. No commit, push or version bump.
- 2026-11-12 19:19 [runner] builder session ran on gpt-sol-high
- 2026-11-12 19:19 [runner] verification skipped: the builder's wpo verify passed on this tree (only the WP file changed since)
- 2026-11-12 19:19 [runner] independent review: routes of gpt models are left out (the builder's)
- 2026-11-12 19:24 [runner] reviewer session ran on claude-opus-high
- 2026-11-12 19:24 [runner] review 1 requested changes: R1-F1
- 2026-11-12 19:24 [runner] round 2 started for builder code-hard
- 2026-11-12 19:28 [builder gpt-sol-high] Added correction-only 3 cm regression and reproduced R1-F1 at 6.7 cm on the small slope and 10.7 cm on stairs. Target blending and weight easing alone do not fix it. Implemented explicit gameplay turn requests and removed camera-orbit triggers per coordinator decision; scratch cleanup command requires native approval.
- 2026-11-12 19:35 [builder gpt-sol-high] Completed 18-point preload, supported-weight and pelvis-easing sweep at all body sizes. No point met contact and correction bounds together; all experimental renderer and tuning changes discarded. Explicit gameplay heading requests now chain turns independently of camera yaw; camera orbit regression passes. Scratch target/popcheck removed with approved command. R1-F1 remains open.
- 2026-11-12 19:38 [builder gpt-sol-high] Camera orbit framing inspected: tour-539 actual matches the original front view; restored that original golden. Tour-359 needed no change in the recheck. A fixed-build final tour is running. Grounding suite is 8 passed and 1 failed: the new correction regression reproduces the 0.162843 m stair jump. A flex-preserving reach experiment still missed the sole bound and was discarded.
- 2026-11-12 19:40 [builder gpt-sol-high] Final fixed-build gallery tour passed in 108.57 s: fresh-process dumps and screenshots, dump pins and all goldens match, including restored front-view 539 and unchanged 359. Physics and animation suites and scoped Clippy pass. R1-F1 remains open with a failing correction-only regression; Handoff documents the discarded experiments and exact evidence. No full make test, commit, push or version bump.
- 2026-11-12 19:40 [runner] builder session ran on gpt-sol-high
- 2026-11-12 19:40 [runner] builder session handed off (it handed off on its own); round not counted; a fresh session continues from its handoff
- 2026-11-12 19:40 [runner] round 2 started for builder code-hard
- 2026-11-12 19:43 [builder gpt-sol-high] Reproduced R1-F1 with per-bone diagnostics. Full support weight throughout swing leaves the slope start jump unchanged at 10.05 cm for the tall body and violates the original motion bound at 16.51 cm; discarded. Investigating near-straight reach sensitivity rather than repeating prior easing sweeps.
- 2026-11-12 19:48 [builder gpt-sol-high] Recorded near-straight slope geometry and three discarded solver experiments in Handoff. Compression reserve plus full terrain targets passes existing sole and motion bounds but correction still reaches 12.35 cm, so no runtime experiment retained. Final focused regression fails at original 16.2843 cm; diagnostic now identifies worst tick and bone. R1-F1 remains open; no verify or fixed claim.
- 2026-11-12 19:48 [runner] builder session ran on gpt-sol-high
- 2026-11-12 19:48 [runner] builder session handed off (it handed off on its own); round not counted; a fresh session continues from its handoff
- 2026-11-12 19:48 [runner] round 2 started for builder code-hard
- 2026-11-12 19:52 [builder gpt-sol-high] Testing soft full-extension IK with a 16-point softness and pelvis-reserve grid, preserving the original acceptance bounds in the restored test. Target blending alone measured 3.14 cm sole error and soft extension at 4 cm measured 3.97 cm; no candidate retained yet.
- 2026-11-12 19:58 [builder gpt-sol-high] Completed the 16-point soft-extension and pelvis-reserve grid at all body sizes: no point met sole, absolute-motion and correction-motion bounds together. Testing unweighted reach preparation separately before discarding experimental runtime changes.
- 2026-11-12 19:59 [builder gpt-sol-high] Blocked for a design decision: may persistent bounded leg-correction state and leg pose evaluation move into simulation, changing SPEC 5.15? Recommend this after the failed soft-IK grid and unweighted-reach probe; all experiments discarded. R1-F1 remains open. Retained only documented bounded-index Clippy expectations for R1-F4; core all-targets Clippy passed. Handoff records measurements and the proposed split.
- 2026-11-12 20:00 [builder gpt-sol-high] Final restored-runtime regression reproduces the original 0.162843 m correction jump at stair tick 345 calf_r, exit 101. Core Clippy and diff whitespace checks pass. No verify, goldens, commit or version change; blocked decision and continuation evidence are in Handoff.
- 2026-11-12 20:00 [runner] builder session ran on gpt-sol-high
- 2026-11-12 20:00 [runner] builder reported blocked; a re-evaluation decides whether the block is real
- 2026-11-12 20:00 [runner] re-evaluating: its builder reported itself blocked
- 2026-11-12 20:04 [runner] evaluator session ran on gpt-sol-xhigh
- 2026-11-12 20:04 [runner] re-evaluation decided escalate frontier
- 2026-11-12 20:04 [runner] round 3 started for builder frontier
- 2026-11-12 20:05 [builder gpt-sol-xhigh] Round 3 context read in full. Investigating a structural contact trajectory fix for R1-F1 while keeping the 3 cm correction bound and renderer-only bone evaluation. Prior tuning grids will not be repeated.
- 2026-11-12 20:13 [builder gpt-sol-xhigh] Discarded incompatible two-foot compression intervals and slope-wide stance anchors. First failed at 5.21 cm sole error; second at 3.15 cm and 13.11 cm correction motion. Testing full end-effector reach preparation with authored flex before foot landing; no bounds or images changed.
- 2026-11-12 20:24 [builder gpt-sol-xhigh] Pelvis trajectory prototype adds bounded sagittal translation without evaluating bones in simulation. It reduced the small slope correction to 3.36 cm but failed the original contact bounds. Diagnosed unreachable targets being mistaken for straight reach in the scalar objective; testing explicit reach feasibility and crossfade stance coverage before retaining any runtime changes.
- 2026-11-12 20:30 [builder gpt-sol-xhigh] Landing preparation now uses build-time next-landing markers and nominal clip travel. The first integration exposed two distinct issues: anticipation was anchoring feet before actual stance, and constant-rate height tracking lagged continuous slopes. Separating stance release from alignment weight and using analytic slope support is under test. No images regenerated and no acceptance bound changed.
- 2026-11-12 20:39 [builder gpt-sol-xhigh] Round 3 stopped under the repeated-experiment rule. All runtime, schema and bake experiments reverted; only worst-tick motion/contact diagnostics retained. Final regression still fails at 0.162843 m against 0.03 m; all six original contact and absolute-motion measurements pass. Formatting, scoped Clippy, animation tests (16 passed, one ignored) and diff checks pass. Status blocked for coordinator trajectory-design re-evaluation; Handoff records rejected designs and logs. No verify, goldens, commits or version changes.
- 2026-11-12 20:39 [runner] builder session ran on gpt-sol-xhigh
- 2026-11-12 20:39 [runner] builder reported blocked; a re-evaluation decides whether the block is real
- 2026-11-12 20:39 [runner] re-evaluating: its builder reported itself blocked
- 2026-11-12 20:43 [runner] evaluator session ran on gpt-sol-xhigh
- 2026-11-12 20:43 [runner] re-evaluation decided revise
- 2026-11-12 20:43 [runner] round 4 started for builder frontier
- 2026-11-12 20:45 [builder gpt-sol-xhigh] Read the round-4 context completely. Building a CPU-only recorded-trajectory feasibility harness before runtime edits; preserving every existing assertion, fixture and clip.
- 2026-11-12 20:49 [builder gpt-sol-xhigh] CPU-only exact-IK trajectory search passes all slope sizes at 2.40-2.99 cm sole error and 2.50-2.78 cm correction motion. Coordinate search fails stairs first at correction ticks 345/322/200; tall maxima are 6.13 cm sole and 6.04 cm correction. Next solve couples the complete sequence before runtime integration.
- 2026-11-12 20:59 [builder gpt-sol-xhigh] Whole-sequence flex-space feasibility passes all slope sizes and small stairs with final physics support and exact renderer validation. Normal/tall stairs still fail at ticks 207/177. Consecutive planted-support intervals show no necessary correction jump above 3 cm; no impossibility or spec-change claim. Saved complete target traces; refining constrained numerical solve only, runtime unchanged.
- 2026-11-12 21:06 [builder gpt-sol-xhigh] Fixed-tread optimizer still fails normal stairs at tick 394: 3.06 cm correction with 2.42 cm contact error. Trace shows a nearly straight rear leg trapped at the old tread edge. Testing a discrete whole-stance tread assignment before continuous smoothing; this is CPU-only and uses the recorded sequence, not runtime future input.
- 2026-11-12 21:14 [builder gpt-sol-xhigh] Whole-stance trajectory plus feasibility-only solving passes five cases. Tall stairs miss by 6.28 micrometres at tick 322, while contact is 2.99957 cm. Tightening numerical guard without changing the 3 cm assertion and adding exact neutral-pose boundary checks for flat release. No runtime code or images changed.
- 2026-11-12 21:22 [builder gpt-sol-xhigh] CPU analytic evaluator now reproduces the actual renderer rotation blend within one micrometre across both real sequences. Its starting slope/stair measurements match existing runtime evidence exactly at 1.8 m: correction 8.6116/10.7189 cm, sole 2.5576/2.7184 cm. Testing variable contact weights bounded by clip swing weights, with exact flat release; all bone sampling remains test-only.
- 2026-11-12 21:35 [builder gpt-sol-xhigh] Exact rotation-blend spike passes slope at all sizes and small stairs, including clip-bounded swing fade and exact flat release. Normal/tall stairs remain infeasible in the tested vertical-pelvis candidates: plane-cell smoothing can leave actual support and is rejected by final physics checks. Testing a CPU-only bounded sagittal pelvis degree of freedom; no runtime, schema, spec or image change.
- 2026-11-12 21:47 [builder gpt-sol-xhigh] Tread-interior polishing removes the false 15 cm support misses. Three normal-body stair refinements still stop at 3.06674 cm sole error and 3.03729 cm correction; the first failure is tick 178 calf_l. An initial tall-body target exceeded the harness flex cap, so restoring the full analytic 0..pi domain and extending baseline-equivalence validation to every size before final evidence.
- 2026-11-12 21:58 [builder gpt-sol-xhigh] Round 4 CPU feasibility spike completed with all-size runtime-baseline equivalence passing. Slopes and small stairs have admissible measured candidate paths; normal and tall stairs fail. Three final normal-body attempts are identical at 3.01972 cm sole and 3.00639 cm correction. Stopped under the repeated-experiment rule; status blocked for a different trajectory-solving approach, not a SPEC-change request. Runtime regression still reproduces 16.2843 cm. Evidence, Try it and Handoff updated; no runtime or images changed, no verify or finding closure.
- 2026-11-12 21:59 [runner] builder session ran on gpt-sol-xhigh
- 2026-11-12 21:59 [runner] builder reported blocked; a re-evaluation decides whether the block is real
- 2026-11-12 21:59 [runner] re-evaluating: its builder reported itself blocked
- 2026-11-12 22:02 [runner] evaluator session ran on gpt-sol-xhigh
- 2026-11-12 22:02 [runner] re-evaluation decided continue
- 2026-11-12 22:02 [runner] round 5 started for builder frontier
- 2026-11-12 22:03 [builder gpt-sol-xhigh] Round 5 context read completely. Reusing validated CPU pose evaluation while replacing fixed tread penalty refinement with per-stance support choices and hard feasibility constraints; runtime and images unchanged.
- 2026-11-12 22:09 [builder gpt-sol-xhigh] Hard half-space projection exposed linear-subproblem residuals rather than a certified path. Replaced its inner solve with a primal-dual constrained QP before continuing discrete tread choices. Stopped the superseded CPU test by its exact PID; no runtime changes.
- 2026-11-12 22:14 [builder gpt-sol-xhigh] Hard QP unit test passes and linearized constraints solve to numerical zero. Discrete higher-tread candidate preserves contact below 3 cm but still adds 3.36 cm correction before landing. Diagnosing nonlinear step rejection at normal tick 396 while the full tread search proceeds; no bounds changed.
- 2026-11-12 22:16 [builder gpt-sol-xhigh] Identified a new solver defect: finite-difference model predicts 0.00069496 m residual while a 0.0001 step yields 0.00074108 m at normal tick 389. Folded swing targets hit the Cartesian square-root boundary. Reparameterizing raw end effectors spherically with exact pose-equivalence assertions; superseded search stopped by PID.
- 2026-11-12 22:20 [builder gpt-sol-xhigh] Spherical hard-constraint solve with central derivatives establishes a normal-body stair trajectory: sole 0.029622195 m, correction 0.029832999 m, absolute motion 0.100120714 m; exact renderer and physics check reports no violation. Next validate all six cases and search tall-body tread assignments before any runtime integration.
- 2026-11-12 22:23 [builder gpt-sol-xhigh] All three recorded slope trajectories and the normal stair trajectory pass exact composed-rig support, reach, absolute-motion and correction checks. Tall stairs still fail at tick 322; per-stance neighbouring tread search is running with first violated constraint logged for each candidate.
- 2026-11-12 22:26 [builder gpt-sol-xhigh] Discrete tread search improves tall stairs: right stance 247..328 on the 1.0 m tread keeps sole error at 0.029501036 m and absolute motion at 0.119224077 m, reducing correction to 0.031928430 m. Remaining worst tick moves to 204; continuing earlier stance choices with all bounds enabled.
- 2026-11-12 22:27 [builder gpt-sol-xhigh] CPU trajectory gate passes all six recordings with exact rig and actual support: tall stair sole 0.029499588 m, correction 0.029499624 m, absolute motion 0.117757523 m. Higher right-foot treads at stances 156..184 and 247..328 resolve tall failures. Full CPU run passed in 277.21 s; moving to causal runtime planning without simulation bone evaluation.
- 2026-11-12 22:35 [builder gpt-sol-xhigh] Target-blending CPU variant passes all slopes and small/normal stairs. Tall stairs improve across three constrained solves from 3.61 to 3.32 to 3.14 cm correction, with final sole 2.951 cm; continuing the converging hard solve before any runtime edits. Original rotation-blend trajectory remains feasible at every size.
- 2026-11-12 22:39 [builder gpt-sol-xhigh] Target-blending renderer variant also passes all six CPU sequences. Tall stair sole 0.029500200 m, correction 0.029801663 m and absolute motion 0.117910891 m; 101.28 s full run. Proceeding with contact and reach geometry planning, while renderer remains the only bone evaluator.
- 2026-11-12 22:48 [builder gpt-sol-xhigh] First causal endpoint/reach prototype fails and exposed test adapter mismatches at crossfade plus incorrect locked horizontal targets on slopes and flat starts. Correcting these before judging the geometric control constraints. Runtime engine remains untouched; both offline all-size certificates remain recorded.
- 2026-11-12 22:52 [builder gpt-sol-xhigh] Causal prototype diagnostics identify two distinct remaining issues: startup activated without a previous correction constraint, and crossfade endpoint interpolation underestimates true reach by up to 6.40 mm. Retaining zero correction history through flat terrain, preparing the swing trajectory toward the selected tread, and testing an explicit crossfade uncertainty allowance; no runtime integration yet.
- 2026-11-12 22:56 [builder gpt-sol-xhigh] Testing a single broad grid of causal geometric response budgets, landing preparation windows and tread bias, with fixed reach uncertainty and unchanged 3 cm contact/correction and 15 cm motion bounds. Rejected policies stop at their first real posed-bone failure; acceptance still requires all six complete recordings.
- 2026-11-12 23:00 [builder gpt-sol-xhigh] Causal grid repeatedly identifies slope tick 62 despite different landing policies. Diagnosed authored reach compression being reconstructed after linear endpoint blending, reintroducing square-root sensitivity. Baking the scalar compression directly and interpolating it as geometry, without runtime bone evaluation; rerunning the causal test on that corrected input.
- 2026-11-12 23:09 [builder gpt-sol-xhigh] Round 5 CPU feasibility step is complete across both terrains and all sizes for original and target-blending evaluators. Final scoped tests: 3 passed, 4 ignored; Clippy and diff checks pass. Restored runtime regression still fails at 0.162842885 m correction. Failed one-tick causal experiments archived and reverted. Recording continuation handoff with status in progress; no verify, finding closure, version, commit or images changed.
- 2026-11-12 23:09 [runner] builder session ran on gpt-sol-xhigh
- 2026-11-12 23:09 [runner] builder session handed off (it handed off on its own); round not counted; a fresh session continues from its handoff
- 2026-11-12 23:09 [runner] round 5 started for builder frontier
- 2026-11-12 23:15 [builder gpt-sol-xhigh] Read full continuation context and archived causal failures. Investigating predictive reach-space controls with authored-relative flex to remove crossfade singularity without runtime bone evaluation; original assertions and runtime remain unchanged.
- 2026-11-12 23:23 [builder gpt-sol-xhigh] Predictive authored-relative prototype rejected at slope tick 67: sole 0.022470 m, correction 0.046148 m despite satisfied scalar constraints. Testing signed flex through the authored near-straight bend-plane crossing and checking endpoint reconstruction independently; runtime remains unchanged.
- 2026-11-12 23:26 [builder gpt-sol-xhigh] Authored-relative endpoint model passed: neutral pose preserved within 0.1 micrometre and worst endpoint discrepancy 0.001414622 m over both complete normal-size recordings. Signed-flex predictive prototype now checks all six cases with stance-owned tread cells; runtime and original acceptance coverage unchanged.
- 2026-11-12 23:31 [builder gpt-sol-xhigh] Signed-flex predictive controls pass complete slopes at all sizes: worst sole 0.026887 m, correction 0.027924 m and absolute motion 0.110814 m. Stairs fail first at small tick 222 correction, normal tick 180 support, tall tick 172 correction, with forecast infeasibility. Replaced instantaneous height forecasts with causal capsule-controller rollout and retained prepared tread choices through landing; stair check running.
- 2026-11-12 23:51 [builder gpt-sol-xhigh] Completed one 12-point predictive horizon/stance-centroid grid in 1024.81 s: no point passed all stair sizes. Discrete support selection chooses the required higher tall right-foot tread at tick 146 but still fails at 0.030194 m correction; small/normal fail at 0.030091/0.030821 m. Added independent hard current-tick projection so infeasible future windows cannot trade away immediate constraints; all-size CPU check running. Runtime, goldens and assertions unchanged.
- 2026-11-12 23:57 [builder gpt-sol-xhigh] Hard current-tick projection preserves all slope bounds but stair paths remain infeasible. Independent rollout diagnostic found up to 0.268334184 m forecast error from observed travel near capsule step collisions; replaying the current requested movement predicts the actual unchanged-input trajectory within 1 nanometre at all three sizes. Testing requested-movement forecasts next; no future input or runtime bone evaluation introduced.
- 2026-11-13 00:19 [builder gpt-sol-xhigh] Independent response audit revalidates all six admissible CPU paths and proves the triangle response bound rejects valid cancellation: tall stairs proxy 0.089097997 m versus actual knee correction 0.029497053 m. Stopping causal policy changes until a baked differential motion metric reproduces those paths. Initial atlas accuracy audit is running. Filesystem filled during a source write; authorized make sweep completed and freed 2.9 GiB in this checkout.
- 2026-11-13 00:38 [builder gpt-sol-xhigh] Baked differential metric matches all six certified trajectories within 0.000010903 m with exact source geometry, and within 0.001252942 m using interpolated baked geometry. Accounted for inactive-IK pole-plane bias and neutral boundaries. Replaced triangle bounds in a test-only causal candidate with this metric plus interpolation guards and a spatial swing fade; complete all-size gate is running. No production or image change.
- 2026-11-13 16:25 [orchestrator] owner approved splitting stairs into WP-0082 and ruled R1-F2 (orbit leaves an idle body alone); scope, steps and criteria 2-3 updated; resumed
- 2026-11-13 16:35 [runner] settled a builder session that outlived its runner (gpt-sol-xhigh): session_error
- 2026-11-13 16:35 [runner] round 5 started for builder frontier
- 2026-11-13 16:35 [runner] recovery report: the runner stopped while it was writing; 6 files written, 0 deleted since 23:09; 1 of 4 Verify commands fail
- 2026-11-13 16:37 [builder gpt-sol-xhigh] Read the full recovery request and identified the passing authored-relative signed-flex slope prototype; integrating that reduced causal geometry path while stairs move to WP-0082. Runtime bounds and fixtures remain unchanged.
- 2026-11-13 16:42 [builder gpt-sol-xhigh] Compact current-contact history passes the full slope prototype at 1.4, 1.8 and 2.1 m; maximum correction 0.028497068 m. A zero-horizon variant fails at tick 74, establishing that preparation remains necessary. Integrated baked flex and renderer interpretation; runtime acceptance next.
- 2026-11-13 16:45 [builder gpt-sol-xhigh] Runtime slope correction regression passes all three body sizes with unchanged bounds: worst sole 0.027087 m, correction 0.027609 m/tick, absolute motion 0.113425 m/tick. Added slope pause/restart and serialized-contact continuation coverage; checking that before captures.
- 2026-11-13 16:47 [builder gpt-sol-xhigh] Slope pause/restart and serialized-contact continuation pass every size; worst sole 0.027091 m, correction 0.027624 m/tick. Short horizons 0/2/4/8 fail and the validated 16-tick forecast remains. Stair goldens removed; original stair checks retained as ignored WP-0082 tests.
- 2026-11-13 16:51 [builder gpt-sol-xhigh] Integrated causal signed-flex contacts with renderer-only pose evaluation and compact serialized history; runtime original and pause/restart slope checks pass all sizes.
- 2026-11-13 16:51 [builder gpt-sol-xhigh] All unchanged 3 cm sole, 3 cm correction and 15 cm absolute motion assertions pass on the runtime slope path, including standing, startup and restart at 1.4, 1.8 and 2.1 m.
- 2026-11-13 16:51 [builder gpt-sol-xhigh] Removed stair goldens and stair rendering acceptance; retained original stair contact and correction tests as ignored tests naming WP-0082, with investigation evidence in docs/grounding-trajectory.md.
- 2026-11-13 16:53 [builder gpt-sol-xhigh] Inspected and refreshed ground-slope-045/100 for the corrected pose. Original turn goldens pass. Fresh-process gallery tour passes in 69.38 s with unchanged dump pins and all gallery goldens. Scoped Clippy and carried-hand/neutral-pose tests pass. Island evidence and one complete make test remain.
- 2026-11-13 16:55 [builder gpt-sol-xhigh] Island rerun completes in 173.22 s and proves fresh-process dump and image equality before the expected old-golden mismatches. Inspected and refreshed island-0240/0420/0780/1200 plus the contact-only final dump. Slope image recheck and fresh-process turn script pass. Starting the required complete make test.
- 2026-11-13 17:03 [builder gpt-sol-xhigh] The complete make test invocation passes grounding: 14 passed, 0 failed, 19 ignored, 370.43 s in debug. This includes original and restart motion bounds, serialized continuation, flat pins and slope/turn goldens. Workspace headless replay tests are next in the same invocation.
- 2026-11-13 17:08 [builder gpt-sol-xhigh] The same complete make test invocation passes all nine headless tests in 205.50 s, including fresh processes, mid-turn loads, gallery pins and goldens. Island replay tests are now running; no workspace failure so far.
- 2026-11-13 17:18 [builder gpt-sol-xhigh] The uninterrupted make test invocation passes both island tests, including fresh-process dumps/images, updated goldens, replay and the unchanged legacy-state pin. Remaining crate tests and doctests continue in the same run.
- 2026-11-13 17:25 [builder gpt-sol-xhigh] One uninterrupted make test completed with exit 0, including every workspace target and doctest; grounding 14 passed/19 ignored, headless 9 passed, island 2 passed with original-state pin. Evidence, inspected image changes and Try it/Handoff are complete. Running final WPO verification.
- 2026-11-13 17:26 [builder gpt-sol-xhigh] Final WPO verification passed: make lint, make build, formatting check and scoped workspace Clippy; status is review. One uninterrupted make test already passed every target and doctest. Rustfmt only formatted the new renderer test. R1-F1 is answered; no commit, version bump or push.
- 2026-11-13 22:35 [runner] settled a builder session that outlived its runner (gpt-sol-xhigh): ok
- 2026-11-13 22:35 [runner] the previous runner stopped mid-build; that round is not counted (4 rounds so far)
- 2026-11-13 22:35 [runner] status is review; re-verifying and re-reviewing without a builder session
- 2026-11-13 22:35 [runner] verification skipped: the builder's wpo verify passed on this tree (only the WP file changed since)
- 2026-11-13 22:35 [runner] independent review: routes of gpt models are left out (the builder's)
- 2026-11-13 22:52 [runner] reviewer session ran on claude-opus-high
- 2026-11-13 22:52 [runner] review 2 requested changes: R2-F1
- 2026-11-13 22:52 [runner] round 5 started for builder frontier
- 2026-11-13 22:52 [runner] recovery report: the runner stopped while it was writing; 24 files written, 0 deleted since 23:09; 0 of 4 Verify commands fail
- 2026-11-13 22:54 [builder gpt-sol-xhigh] Read the complete request and review ledger. R2-F1 is valid: the planner rebuilds finite-difference constraint Jacobians and solves cold from current contacts. Recording a release island baseline before replacing repeated geometry work with analytic derivatives; all slope bounds remain unchanged.
- 2026-11-13 22:59 [builder gpt-sol-xhigh] Analytic support and motion gradients pass independent central-difference checks, including straight-leg crossings. Both unchanged all-size slope and pause/restart tests pass. The dense QP remains too costly; testing a sparse dual coordinate solve against the original minimum-norm QP and full runtime constraints.
- 2026-11-13 23:02 [builder gpt-sol-xhigh] Sparse dual QP passes the independent minimum-norm check and both complete runtime slope scripts at all sizes. Release island mean drops from 18.182 to 1.391 ms; p95 is 3.397 ms, so the budget finding remains open. Caching forecast geometry and skipping zero multiplier updates next.
- 2026-11-13 23:05 [builder gpt-sol-xhigh] The cached sparse solver passes every original slope and pause/restart assertion at all three sizes. The same 16-tick horizon with four coarse capsule queries also passes; every-tick support rays and animation geometry are retained. Added an ignored four-walker timing regression to measure remaining simulation headroom. Final profiles and image/replay checks are next.
- 2026-11-13 23:07 [builder gpt-sol-xhigh] Four-walker stress timing reveals another expensive case despite the passing single-island p95: 60.317 ms p95 for four 20-degree slope walkers. Keeping that failing ignored timing guard. Running one iteration-budget grid (2/4/8/16 outer steps), preserving all original accuracy assertions and measuring four-walker cost serially; no image refresh until both gates pass.
- 2026-11-13 23:12 [builder gpt-sol-xhigh] Rejected the entire 2/4/8/16 outer-step grid: each violates the unchanged contact or correction bounds, so the original limit is restored. An active-set QP passes independent dependent-row and 17-tick preparation tests plus both slope accuracy scripts, but four-walker p95 is still 46.770 ms. Measuring stalled forecast residuals before choosing the next optimization; R2-F1 remains open.
- 2026-11-13 23:21 [builder gpt-sol-xhigh] Diagnostics show most stress solves converge but require 12-64 cold outer iterations, with almost no QP fallback. Added deterministic simulation-only forecast warm starts to Walker; snapshots retain exactly the existing 128-byte shape. The save/contact regression now restores the full walker as well as contacts, and the legacy island pin strips only the added grounding state. Accuracy and four-walker performance are running again.
- 2026-11-13 23:23 [builder gpt-sol-xhigh] Warm-start retention reduces four-walker median to 0.336 ms, but p95 remains 6.547 ms and the tall-body correction reaches 3.139 cm. A saved-state comparison also exposed PlayerRig view being intentionally transient; the test now compares persisted fields while retaining exact contact checks. Running one combined warm-start work/decay/motion-margin grid with every original bound enabled; snapshots still carry no forecast state.
- 2026-11-13 23:31 [builder gpt-sol-xhigh] The combined warm-start grid completed: no 2/4/8-step, 0.9/1.0-decay, 24/26-mm-margin point passed accuracy and four-walker timing together. Retained all failures as evidence. Testing a structural warm-start improvement: repair the single newly introduced terminal sample before the coupled solve and fully solve clip switches; tighter internal motion margin preserves the original 3 cm assertion.
- 2026-11-13 23:36 [builder gpt-sol-xhigh] Discarded saved-horizon, terminal-repair and current-only projection variants: they fail unchanged slope motion bounds, including a missed swing release. Restored the passing full-horizon solve and original save/snapshot schema. Testing an interior target for linearized motion constraints to avoid slow convergence along curved constraint boundaries; all 80 allowed outer steps remain available.
- 2026-11-13 23:46 [builder gpt-sol-xhigh] Stopped under the three-unproductive-experiment rule after interior targets, unrestricted backtracking and signed angular faces all retain high stress cost. Removed those variants, the active-set solver and all saved-horizon state. Final retained analytic/cached/sparse path passes original and pause/restart slope bounds at all sizes: sole 0.027096 m, absolute 0.113658 m, correction 0.028323 m. Four walkers still fail at 64.747 ms p95. R2-F1 stays open; recording a re-evaluation handoff after final build/profile checks.
- 2026-11-13 23:48 [builder gpt-sol-xhigh] Final island release profile passes the single-character budget: mean 0.533 ms, p95 1.123 ms, versus 18.182/26.458 before. Four-walker p95 still fails at 64.747 ms, so R2-F1 is not answered fixed. make fmt lint build, three planner unit tests, all-size original/restart slope checks and the pinned flat dump pass. Performance evidence, rejected designs, exact commands and remaining image/full-test work are recorded in Handoff. Setting blocked for re-evaluation under the explicit three-unproductive-experiment stop rule.
- 2026-11-13 23:49 [runner] builder session ran on gpt-sol-xhigh
- 2026-11-13 23:49 [runner] builder reported blocked; a re-evaluation decides whether the block is real
- 2026-11-13 23:49 [runner] 3 re-evaluations have not made it converge; handed to the orchestrator
- 2026-11-14 10:45 [orchestrator] R2-F1 way forward decided with Sol (Context): measure one walker on the stress path first, then grounding level of detail with deterministic selection; criteria 7-8 added; R2-F5 to a follow-up WP; status changes_requested; resumed
- 2026-11-14 10:52 [runner] round 6 started for builder frontier
- 2026-11-14 10:53 [builder gpt-sol-xhigh] Read complete round 6 context and preserved the existing stress trajectory in a shared timing harness. Measuring one walker before any level-of-detail changes.
- 2026-11-14 10:55 [builder gpt-sol-xhigh] The required one-walker release stress measurement fails: mean 5.819025 ms, p50 2.848832, p95 17.654845, p99 18.788014, max 20.726960; budget 2.0 ms p95. This times movement and contacts only, so snapshot extraction cannot rescue the result. Per the owner gate, do not proceed to grounding level of detail; recording the reproducible timing guard and evidence.
- 2026-11-14 10:56 [builder gpt-sol-xhigh] One-walker stress gate is 17.654845 ms p95. Scoped grounding Clippy passes. Testing one structural feasibility-projection design over 64/256/1024 sweeps against unchanged all-size accuracy plus single-walker timing; no LOD or image edits.
- 2026-11-14 11:00 [builder gpt-sol-xhigh] Direct nonlinear projection at 1024 sweeps passes both unchanged all-size slope scripts but fails timing at 29.832699 ms p95; 64/256 sweeps fail accuracy too. Testing saved feasible-forecast projection with full residual checks and an uncapped original-solver fallback; no LOD work yet.
- 2026-11-14 11:02 [builder gpt-sol-xhigh] Saved feasible-forecast projection is rejected: single-walker p95 16.769820 ms and tall-body correction 0.031232 m. Its source/cache changes are restored. Testing whether excessive numerical residual precision causes the remaining cold-solver cost, over one 1e-6/1e-4/1e-3/1e-2 tolerance grid with unchanged accuracy assertions.
- 2026-11-14 11:05 [builder gpt-sol-xhigh] Residual tolerance is not the main cost: 1e-6/1e-4/1e-3 retain accuracy but fail p95 at 20.870116/13.709637/12.970055 ms; 1e-2 still costs 9.444440 ms and violates contact. Restored the original. Testing inner QP sweep counts 8/32/128 while retaining 80 outer iterations and every accuracy assertion; this differs from the previously rejected outer-iteration cap grid.
- 2026-11-14 11:09 [builder gpt-sol-xhigh] Inner QP sweep grid rejected: 8/32 break accuracy at 2.375976/5.205742 ms p95; 128 passes accuracy but costs 14.211370 ms. The original is restored. Final structural check retains a saved shifted forecast with the original full 80-by-256 solve and a 24 mm internal response guard; this does not repeat the prior 2/4/8 outer-step warm grid.
- 2026-11-14 11:14 [builder gpt-sol-xhigh] Full 80-by-256 warm solve with 24 mm guard passes both all-size accuracy scripts but fails p95 at 22.691671 ms. Existing trajectory evidence identifies double-projected observed movement as a forecast-model error. Checking that cause on the actual slope, then testing saved full solves with requested movement and per-tick capsule forecasts; no constraints relaxed.
- 2026-11-14 11:16 [builder gpt-sol-xhigh] Independent actual-controller slope diagnostic passes: repeated observed movement drifts 0.046900639 m over 16 ticks, while repeated requested movement has 0.000000000 m error at printed precision and is asserted below 1 nanometre. Requested-motion full-warm performance and unchanged all-size accuracy are running.
- 2026-11-14 11:17 [builder gpt-sol-xhigh] Requested-motion full-warm candidate passes all-size accuracy and improves mean to 1.564594 ms, but p95 remains 12.770388 ms. Testing continuity of the saved initial guess through clip changes, removing the cold reseed while retaining complete feasibility checking and full solver limits.
- 2026-11-14 11:19 [builder gpt-sol-xhigh] Continuous warm initial guesses also retain all-size accuracy but fail p95 at 11.287946 ms. Every solver/cache/forecast experiment is restored; only the new timing guard and evidence will remain. Following the owner first-gate instruction, no LOD work proceeds. Checking the restored source, formatting, scoped Clippy and the original plus restart accuracy scripts before handoff.
- 2026-11-14 11:22 [builder gpt-sol-xhigh] Blocked at the owner-directed first gate: the restored one-walker stress path costs 19.812943 ms p95 versus 2.0 ms. Both unchanged all-size accuracy tests pass, with maxima 0.027096 m sole, 0.028323 m correction and 0.113658 m absolute motion; formatting, scoped Clippy and diff checks pass. All experiments are discarded and documented. Per the explicit gate, no LOD or later round-6 work proceeds; planner cost reduction remains necessary. No full workspace or WPO verification pass is claimed; no finding closure, version, commit or push.
- 2026-11-14 11:22 [runner] builder session ran on gpt-sol-xhigh
- 2026-11-14 11:22 [runner] builder reported blocked; a re-evaluation decides whether the block is real
- 2026-11-14 11:22 [runner] re-evaluating: its builder reported itself blocked
- 2026-11-14 11:27 [runner] evaluator session ran on gpt-sol-xhigh
- 2026-11-14 11:27 [runner] re-evaluation decided revise
- 2026-11-14 11:27 [runner] round 7 started for builder frontier
- 2026-11-14 11:29 [builder gpt-sol-xhigh] Round 7 context read in full. Adding test-only phase timing, work counters and residual diagnostics to the unchanged 240-tick stress solve before any planner or LOD changes.
- 2026-11-14 11:34 [builder gpt-sol-xhigh] Unchanged stress diagnosis captured all 240 solver inputs. Slow tick 230 spends 16.928 of 18.516 ms in QP, with 66 outer iterations and 16835 sweeps. Three solves exit line search with residuals up to 0.007328 m; testing the linear-solver conditioning separately from physics.
- 2026-11-14 11:42 [builder gpt-sol-xhigh] CPU norm-constrained prototype removes the tangent-motion tail on captured slow inputs and passes both complete causal slope scripts at every body size. Its full single-walker timing still fails at 33.802586 ms p95. Profiling its remaining inner-solve tail before any runtime integration or LOD.
- 2026-11-14 11:47 [builder gpt-sol-xhigh] A separating-dual infeasibility certificate reduces prototype p95 from 33.802586 to 7.749902 ms while both all-size accuracy scripts still pass. The remaining experiment retains the norm-constrained trajectory and repeats requested movement; its history is serializable in the test-only walker and save coverage now restores the full walker.
- 2026-11-14 11:50 [builder gpt-sol-xhigh] CPU-only structural candidate passes all three gates together: single-walker p95 0.802712 ms, all-size original and pause/restart accuracy pass with maxima 0.026223 sole, 0.029143 correction and 0.116222 absolute motion. Integrating norm-preserving subproblems, infeasibility certificates and serialized causal history before rerunning the unchanged production gates.
- 2026-11-14 11:53 [builder gpt-sol-xhigh] The unchanged production guards now pass together: both full all-size slope accuracy scripts and the 240-tick single-walker release timing test. Planner history and requested travel survive full-walker serialization. Proceeding to deterministic LOD selection, transition handling and turn remainders.
- 2026-11-14 12:38 [builder gpt-sol-xhigh] Slow-tick diagnosis is retained with phase timings, outer/sweep/trial counts, nonlinear and QP residuals, exit reasons and a physics-free five-tick capture. The unchanged solver spends 93.8 percent of measured phase time in QP; docs/grounding-solver.md records rejected exact-half-space and successful norm-preserving prototypes.
- 2026-11-14 12:38 [builder gpt-sol-xhigh] The structural runtime candidate passed both original all-size accuracy scripts and the unchanged single-walker guard at 1.076310 ms p95 before LOD. New LOD motion tests now pass every size using the previously validated baked differential metric, with worst correction 0.028333 m. Full island plus four walkers and final regression checks are running serially.
- 2026-11-14 13:07 [builder gpt-sol-xhigh] Scoped Clippy passes. Core policy tests (2), animation tests (18 plus one ignored) and physics unit tests (70) pass, including arbitrary turn remainders and queued headings. Actual 1200-tick island water playback now measures 0.025987748 m maximum correction and 269 neutral swimming ticks. Final causal, policy-budget and full-island guards are running serially.
- 2026-11-14 13:12 [builder gpt-sol-xhigh] Final causal gates pass together: original and restart accuracy at every size, flat dump pin, all LOD crossings and saved transitions, actual island swimming, single/four-budgeted timings, and the full 1200-tick island with five sloped walkers. The full island holds 1.568891 ms p95 with N=1 and 128 work units; all selected walkers are fully planned for 854 ticks. The 12-point policy sweep is retained as calibration evidence.
- 2026-11-14 13:12 [builder gpt-sol-xhigh] Feasibility and mode transitions pass the unchanged posed-rig bounds. Baked differential response accounts for bend-plane bias without runtime bones; current prefixes and speculative suffixes are checked separately, non-finite geometry falls back without panic, and swimming becomes neutral for 269 ticks with maximum correction 0.025987748 m. Scope remains slopes and turning; R2-F5 stays deferred.
- 2026-11-14 13:12 [builder gpt-sol-xhigh] Criterion 7 full-island measurement passes: player plus four additional walkers on the real streamed island, all five exercise slopes, full-step p95 1.568891 ms versus 2.820649 ms at first five-character integration. Single-walker and standalone stress paths are retained; the unbudgeted four-full-planner diagnostic is explicitly distinguished from the game policy guard.
- 2026-11-14 13:22 [builder gpt-sol-xhigh] Release make build passes. Inspected and refreshed only ground-slope-045/100 for the new grounded stance; the three turn goldens pass unchanged and were inspected. Fresh-process turn replay passes. Gallery and island fixed-build image/dump replay checks are running; the required uninterrupted workspace test remains.
- 2026-11-14 13:38 [builder gpt-sol-xhigh] All affected frames have been inspected: refreshed slope 045/100, dais 359/400 and island 0780/1200 plus the contact/history dump; island 0000/0240/0420/0540 and all turn/flat goldens stay unchanged. Gallery and island fresh processes agree, and legacy pins pass. Final RTX 4080 island --profile tick is mean 0.387 ms, p95 0.912 ms. One uninterrupted make test has started for the final implementation and inspected references.
- 2026-11-14 13:51 [builder gpt-sol-xhigh] The first uninterrupted make test command ended with exit 143 after grounding, all nine headless tests and the island CPU replay passed; no assertion failure is logged. No test processes remain in this checkout. Re-running the complete make test through a managed local process with its PID, log and exit status recorded, so command-session lifetime cannot truncate the required gate.
- 2026-11-14 13:57 [builder gpt-sol-xhigh] Recorded the measured fix for blocking R2-F1. WPO accepts finding answers only for blocking findings; R2-F2/F3/F4 fixes and passing scoped regressions are documented in the current Handoff. R2-F5 remains the approved follow-up. The full workspace test is still running; final verification remains pending.
- 2026-11-14 14:02 [builder gpt-sol-xhigh] The managed uninterrupted make test run has passed all nine headless checks in 470.83 s, including flat goldens, fresh-process turning and save/load, and the island CPU replay. The island fresh-process reference check and remaining workspace targets continue in this same invocation.
- 2026-11-14 14:10 [builder gpt-sol-xhigh] The same uninterrupted make test invocation has now passed both island tests, including fresh-process images/dumps, the inspected references and the unchanged legacy-state pin. Recording/replay and save-session checks also pass. Remaining terrain, crate targets and doctests continue.
- 2026-11-14 14:22 [builder gpt-sol-xhigh] One uninterrupted final make test completed with exit 0: 635 passed, zero failed and 40 ignored across 70 suites, including every workspace target and doctest. All nine headless checks, both island tests, flat pins, fresh-process replay and carried-light alignment pass. Handoff records the earlier exit 143 separately. Running final WPO verification.
- 2026-11-14 14:23 [builder gpt-sol-xhigh] Final WPO verification passed make lint, make build, formatting check and scoped Clippy across nine affected or dependent packages; status is review. One uninterrupted make test already passed 635 tests with zero failures and 40 ignored across every workspace target and doctest. All inspected references, flat pins, replay, carried lights and performance gates are recorded. No version bump, commit, push or reviewer was started.
- 2026-11-14 14:24 [runner] settled a builder session that outlived its runner (gpt-sol-xhigh): ok
- 2026-11-14 14:24 [runner] the previous runner stopped mid-build; that round is not counted (6 rounds so far)
- 2026-11-14 14:24 [runner] status is review; re-verifying and re-reviewing without a builder session
- 2026-11-14 14:24 [runner] verification skipped: the builder's wpo verify passed on this tree (only the WP file changed since)
- 2026-11-14 14:24 [runner] independent review: routes of gpt models are left out (the builder's)
- 2026-11-14 14:24 [runner] paused at the orchestrator's request before its next session; round not counted; status review
- 2026-11-14 15:37 [runner] status is review; re-verifying and re-reviewing without a builder session
- 2026-11-14 15:37 [runner] verification skipped: the builder's wpo verify passed on this tree (only the WP file changed since)
- 2026-11-14 15:37 [runner] independent review: routes of gpt models are left out (the builder's)
- 2026-11-14 15:46 [runner] reviewer session ran on claude-opus-high
- 2026-11-14 15:46 [runner] review 3 requested changes: R3-F1
- 2026-11-14 15:46 [runner] round 7 started for builder frontier
- 2026-11-14 15:47 [runner] recovery report: the runner stopped while it was writing; 29 files written, 0 deleted since 11:27; 0 of 4 Verify commands fail
- 2026-11-14 15:50 [builder gpt-sol-xhigh] Read the full round-7 request and added an all-size signed slope-turn regression covering idle and post-walk entry, completion, and saved continuations. Baseline reproduction is compiling; inspecting bounded contact conversion before the runtime fix.
- 2026-11-14 15:52 [builder gpt-sol-xhigh] R3-F1 reproduced exactly at 0.317866 m correction and 0.312308 m absolute motion. Bounded terrain-turn transitions now pass all 12 signed idle/post-walk cases and saved continuations at every size: worst correction 0.028960 m and absolute 0.112703 m. Flat turns retain their original direct path. Added quiet preflight to the supplementary four-walker guard and restored the reference solver diagnostic selector; scoped regressions are next.
- 2026-11-14 15:56 [builder gpt-sol-xhigh] The initial bounded blend passed motion but additional planted-foot measurement exposed up to 0.334854 m drift during slope turns. Replacing the delayed turn target with captured grounded footprints and support clearance, retaining the response bound and bounded planner return. This new measurement is diagnostic until the footprint fix passes.
- 2026-11-14 15:58 [builder gpt-sol-xhigh] Grounded-foot capture resolves the additional drift defect. All 36 all-size idle/post-walk turns at plus/minus 90, 130 and 180 degrees pass: sole 0.026386 m, correction 0.028960 m, absolute 0.112703 m and planted drift 0.022666 m. Saved entry/turn/return continuations and return to feasible planning pass. Serial focused, performance, reference-diagnostic and uninterrupted workspace checks are running with per-stage logs and exit status.
- 2026-11-14 16:03 [builder gpt-sol-xhigh] Final focused suites pass 18 tests. Single-walker timing passes at 1.071582 ms p95. The supplementary four-walker guard correctly skips its assertion at load 82.32 on 32 CPUs and 84.8 percent busy, measuring 2.001426 ms. Full-island timing fails at 2.376638 ms p95 under this load; no quiet-machine pass is claimed. Continuing the reference diagnostic and full workspace correctness checks before reassessing machine load.
- 2026-11-14 16:05 [builder gpt-sol-xhigh] R3-F2 diagnostic recheck passes and now exercises the half-space reference: tick 69 takes 62 outer iterations / 15872 sweeps and tick 230 takes 65 / 16586, rather than at most five conic iterations. One uninterrupted make test is running; animation, app, asset, audio, core, demo unit suites and carried-light checks have passed so far. Busy timing failure is recorded in performance docs.
- 2026-11-14 16:06 [builder gpt-sol-xhigh] The same uninterrupted make test has passed foliage rendering, grounding 14 tests, expanded LOD/turn coverage 4 tests, and instrumented solver 25 tests, with zero failures. The nine fresh-process headless checks are now running.
- 2026-11-14 16:11 [builder gpt-sol-xhigh] All nine fresh-process headless checks pass in the same uninterrupted make test (250.40 s), including turn replay, mid-turn loads, flat gallery pins/goldens, audio determinism and carried-light checks. The island replay and reference-image suites are now running.
- 2026-11-14 16:15 [builder gpt-sol-xhigh] Both island tests pass in the same uninterrupted make test (223.63 s), including fresh-process images/dumps and the unchanged legacy-state pin. Recording, save-session, outfit and world checks also pass. No golden or pinned dump has changed in this revision; remaining render/tool targets and doctests continue.
- 2026-11-14 16:22 [builder gpt-sol-xhigh] The uninterrupted make test has passed 629 tests with zero failures through the pixel-crawl reports (142.52 s). The final preview integration checks and doctests remain.
- 2026-11-14 16:23 [builder gpt-sol-xhigh] One uninterrupted make test completed with exit 0: 636 passed, zero failed, 40 ignored, every workspace target and doctest. All nine headless checks, both island checks, flat pins, replay and carried lights pass. Checking current load before one final island timing rerun, then WPO verification.
- 2026-11-14 16:24 [builder gpt-sol-xhigh] Final island retiming passes its unchanged 2 ms assertion at 1.625591 ms p95 (mean 1.024627), with selected walkers fully planned for 854 ticks and all five on slopes. Load fell from 82.32 to 11.54; CPU activity was 38.9 percent. The initial busy failure is retained separately. Full make test passes 636 tests with zero failures. Handoff and performance evidence are complete; running WPO verification.
- 2026-11-14 16:26 [builder gpt-sol-xhigh] Final WPO verification passed make lint, make build, formatting check and scoped Clippy across all nine affected/dependent packages; status is review. One uninterrupted make test passed 636 tests with zero failures and 40 ignored across 70 suites. All 36 slope-turn cases and saved continuations pass; final island p95 is 1.625591 ms. Initial busy timing failure is retained. Only rustfmt changed source after testing. No version bump, commit, push or reviewer.
- 2026-11-14 16:26 [runner] builder session ran on gpt-sol-xhigh
- 2026-11-14 16:26 [runner] verification skipped: the builder's wpo verify passed on this tree (only the WP file changed since)
- 2026-11-14 16:26 [runner] independent review: routes of gpt models are left out (the builder's)
- 2026-11-14 16:34 [runner] reviewer session ran on claude-opus-high
- 2026-11-14 16:34 [runner] review 4 requested changes: R4-F1
- 2026-11-14 16:34 [runner] re-evaluating: 2 rounds failed since the last re-evaluation
- 2026-11-14 16:40 [runner] evaluator session ran on gpt-sol-xhigh
- 2026-11-14 16:40 [runner] re-evaluation decided revise
- 2026-11-14 16:40 [runner] round 8 started for builder frontier
- 2026-11-14 16:41 [builder gpt-sol-xhigh] Read the entire round-8 request. Beginning the required CPU-only cancellation trace on the unchanged runtime before a recovery prototype; no runtime edits or new delegates.
- 2026-11-14 16:46 [builder gpt-sol-xhigh] Baseline reproduced R4-F1 exactly: tall negative-90 k45 correction 0.082455447 m and LOD stuck at 32. First stale publication is tick 253: reconstructed sole response differs by 0.062063617 m despite unchanged contacts. The first planted-sole violation already occurs at cancellation tick 245 (0.083304747 m), so updating stale history alone cannot meet the recovery contract. Testing current support and the baked differential metric together in test-only code.
- 2026-11-14 16:50 [builder gpt-sol-xhigh] The support-aware current-tick prototype removes the freeze and meets sole contact but fails correction at tick 267 (0.031370875 m). Publishing a prepared forecast with a current-prefix-only knee metric still fails at tick 266 (0.033705453 m). Diagnosis: forecast angular proxies do not prepare actual knee correction through the authored straight-leg crossing. Testing coupled differential constraints across the forecast; rejected designs and their first failures are recorded in docs/grounding-trajectory.md.
- 2026-11-14 16:54 [builder gpt-sol-xhigh] CPU-only tall negative-90 k45 recovery now passes the actual rig: sole 0.025998730 m, correction 0.029139604 m, absolute 0.112657228 m; four saved continuations match and feasible planning returns within the 60-tick guard. The isolated defect was invalidated forecast preparation: turn mode discarded current requested movement and recovery forecast held body heading fixed despite its continuing walk turn. Preserving requested motion and forecasting observed heading progress resolves this fixture. Running the complete all-size signed 5..59 cancellation matrix before runtime integration.
- 2026-11-14 16:59 [builder gpt-sol-xhigh] The expanded spike exposed early tall-body cancellation failures at k5/6: the return reused the turn demotion counter and completed before the restarted gait was prepared. Resetting return progress at the detected end of turn history, instead of changing easing rates or iteration counts. Stopped the superseded matrix by its exact test PID; no timing or runtime pass is claimed.
- 2026-11-14 17:03 [builder gpt-sol-xhigh] The original pre-turn runtime is now retained exactly in the spike. All 13 focused tall-body cases pass (k45 and both signs of 90/180 at k5/6/59): sole maximum 0.026000026 m, correction 0.028959613 m, absolute 0.119326638 m, with saved continuations and the 60-tick guard. Retaining differential-metric validation after return to planning prevents a later correction failure at tick 255. Running all 660 cases, with saved continuations on k5/45/59 at every size and sign; also recording planner work before integration.
- 2026-11-14 17:07 [builder gpt-sol-xhigh] The retained-metric matrix rejects two additional combinations: tall negative-turn k20 sole 0.030167348 m at tick 224; normal negative-turn k27 correction 0.030087780 m at tick 248. The latter costs 57483 deterministic planner units at cancellation, so this candidate is unsuitable for integration even where accuracy passes. Isolated conditioning defect: differential motion norms were reduced to tangent half-spaces in the spike. Prototyping norm-preserving differential constraints, analogous to the already demonstrated endpoint solver fix; no bounds relaxed and no runtime recovery integrated.
- 2026-11-14 17:11 [builder gpt-sol-xhigh] Norm-preserving differential constraints reduce the normal k27 spike from 57483 to 1968 units, but a complete guard diagnosis finds no immediately acceptable point. The 25 mm internal guard passes measured accuracy on the difficult fixtures yet falsely retains LOD at tick 267: the new differential constraint was compared to its optimization target, unlike the documented 28 mm current-prefix safety guard. Corrected that test-only classification while preserving the 28 mm prefix guard and all actual 30/30/150 mm assertions. Running the full matrix on this candidate before integration.
- 2026-11-14 17:17 [builder gpt-sol-xhigh] The remaining failures begin from turn contacts captured near the edge of the allowed sole-height band. Testing a structural turn precondition: keep captured horizontal footprints, but center terrain-turn clearance on support through the existing bounded response filter; retain the 1 cm terrain swing lift and every planted-drift/contact/motion assertion. Also corrected the current-prefix endpoint check to the existing documented 28 mm guard, rather than an accidental 27 mm guard after the internal target changed. The full matrix is running; runtime remains unchanged.
- 2026-11-14 17:24 [builder gpt-sol-xhigh] New isolated invariant: normal negative-90 k30 fails at tick 251 on foot_l (the ankle), while both current and previous sole responses match the actual rig within 1 mm and the planner reports zero residual. Foot yaw/tilt changes separate ankle motion from the constrained ball motion; no ankle norm is currently constrained. Adding simulation-owned published ankle-response history and forecast ankle-motion constraints in the CPU-only spike. This directly addresses the requested full foot-yaw/tilt recovery contract; no future input or runtime bone sampling.
- 2026-11-14 17:26 [builder gpt-sol-xhigh] The ankle-history/cone candidate passes every focused cancellation reproduction so far, including normal k30, normal k27, tall k20/k45 and both signed tall k5/6/59 cases: maximum sole 0.026128911 m, correction 0.028959613 m, absolute 0.128409566 m. Published ankle response is now advanced inside the test-only simulation API and survives saves. Running all 660 cancellation cases plus the original 36 completed-turn cases before integration. Measured post-turn work still exceeds 128 in some fixtures (up to 547 units in the focused set); no budget pass is claimed.
- 2026-11-14 17:33 [builder gpt-sol-xhigh] The ankle candidate passes the original 36 completed-turn cases, including every planted-drift bound and saved continuation. The expanded cancellation matrix still fails tall negative-turn k23 at tick 228 (sole 0.031144594 m). Controller audit excludes prediction error: coarse versus exact physics differs by at most 21 nanometres. The initial cancelled-turn forecast already misses a motion constraint five ticks ahead; the residual moves deterministically toward the present until failure. Testing a support-derived cold forecast instead of repeating the old turn controls over changing future clip geometry; cached feasible forecasts remain unchanged.
- 2026-11-14 17:36 [builder gpt-sol-xhigh] Rejected the support-derived cold seed: it converges to the same tall k23 support conflict and adds no useful feasibility. The remaining conflict couples the sole-response guard with the knee metric, although their measured interpolation errors differ: ankle/ball geometry is exact outside crossfade, while the knee metric needs a larger uncertainty allowance. Testing separate internal guards (27 mm endpoint/ankle, 25 mm knee) under the unchanged 28 mm prefix validator and actual 30/30/150 mm assertions. No runtime integration or budget claim.
- 2026-11-14 17:38 [builder gpt-sol-xhigh] Separate knee and endpoint guards remove the earlier k23 support failure and all normal-size ankle failures, but tall negative-turn k26 still exceeds actual ball correction by 0.109 mm at tick 232. Its forecast is already infeasible several ticks earlier under the stricter optimization support target. Testing the existing documented 28 mm support safety guard consistently throughout recovery forecasting and prefix validation, retaining 2 mm for posed-sole geometry error; the actual 3 cm support/correction and 15 cm motion assertions remain unchanged.
- 2026-11-14 17:51 [builder gpt-sol-xhigh] Stopped under the required three-unproductive-experiments rule after cold-seed, separate-guard and support-guard refinements repeated the remaining forecast infeasibility. R4-F1 stays open and WP status is blocked. Restored runtime and schema; retained a failing cancellation regression and baked-response audit. Final scoped run: 1 passed, 1 failed, exit 101, reproducing correction 0.082455447 m and stale response 0.062063617 m; four saves match. make fmt, scoped Clippy (11.59 s) and git diff --check pass. All 29 logs, rejected source bundle and exact continuation commands are preserved under .orchestration/tasks; docs and Handoff describe the ankle-motion omission, incomplete forecasts, budget overrun and remaining work. No full workspace, performance or WPO verification pass, finding closure, image refresh, version change, commit or push.
- 2026-11-14 17:52 [runner] builder session ran on gpt-sol-xhigh
- 2026-11-14 17:52 [runner] builder reported blocked; a re-evaluation decides whether the block is real
- 2026-11-14 17:52 [runner] re-evaluating: its builder reported itself blocked
- 2026-11-14 17:58 [runner] evaluator session ran on gpt-sol-xhigh
- 2026-11-14 17:58 [runner] re-evaluation decided revise
- 2026-11-14 17:58 [runner] round 9 started for builder frontier
- 2026-11-14 18:01 [builder gpt-sol-xhigh] Read the complete round-9 request and preserved the restored runtime. Auditing current baked crossfade geometry and the archived k23/k27 recovery candidate before solver changes; no bounds or fixtures changed.
- 2026-11-14 18:07 [builder gpt-sol-xhigh] Physics-free archived-candidate audit passes exact-rig reconstruction below 0.11 micrometre. Baked crossfade error reaches 8.80 mm in consecutive knee correction, 3.37 mm in ball correction, but only 0.824 mm in support height for k27; the 2 mm motion reserve is insufficient. Correcting test-only crossfade geometry before any recovery integration.
- 2026-11-14 18:16 [builder gpt-sol-xhigh] Independent whole-sequence exact-rig reference finds a fixed-turn continuation for k23 and k27; k27 needs one constrained update after cancellation, so turn preparation is not yet necessary. A half-angle landing experiment was rejected at 30.410 mm support and 4162 work units. Validating the reference with final posed-sole physics and measuring the knee metric error before a precision-derived causal candidate.
- 2026-11-14 18:20 [builder gpt-sol-xhigh] Exact-rig continuation validation passes both difficult windows through tick 419: k27 sole/correction/absolute 29.446/29.426/108.498 mm. The one-tick crossfade table reduces endpoint uncertainty below 0.11 micrometre and measured knee metric error to 0.009 mm. A 29 mm test-only guard with 1 mm measured reserve passes 60 causal size/sign/offset cases and saved continuations, with complete recovery forecasts checked. Running all 660 before policy-budget tests; runtime remains unchanged.
- 2026-11-14 18:22 [builder gpt-sol-xhigh] All 660 causal cancellations pass through tick 419 with the unchanged 30/30/150 mm assertions, saved continuations, the 60-tick deadline and complete recovery-forecast checks. Crossfade lookup uses baked scalar geometry. Runtime is still unchanged. Checking the original 36 completed turns and real 128-unit policy with transition work charged before integration.
- 2026-11-14 18:27 [builder gpt-sol-xhigh] The 36 completed-turn cases pass, including planted drift and saves. Corrected precision instrumentation now includes inactive IK plane bias; remaining measured metric error is below 0.010 mm in passing policy cases. The real 128-unit policy still fails complete continuation at tall k23 tick253 (22.878 mm residual) despite a valid current prefix. No runtime integration proceeds; capturing that deterministic budget window for structural diagnosis.
- 2026-11-14 18:36 [builder gpt-sol-xhigh] Captured tick253 diagnosis isolates invalid terminal-control reuse: 136.209 mm support residual and 159 units. Algebraic box rewriting worsens cost to 870 and cone scaling still needs 152; neither is retained in the candidate. Response-preserving terminal extension solves the same captured state in 68 units with explicit feasibility and its preparation charged. Testing full default-policy fixtures and then all 660 cases before integration.
- 2026-11-14 18:52 [builder gpt-sol-xhigh] Stopped under the explicit three-unproductive-experiments rule: retained dual multipliers, the full over-relaxation grid, and active-box refinement all repeat the default-policy continuation-budget failure. Accuracy and exact-rig feasibility are established; 128-unit causal recovery is not. Preserving self-contained precision/reference tests and complete rejected-source evidence, with runtime unchanged. R4-F1 remains open; no verification or performance pass is claimed.
- 2026-11-14 19:00 [builder gpt-sol-xhigh] Completed the response-precision audit with committed text fixtures and self-contained CPU tests at all three sizes. The original bake regression fails its 2 mm motion reserve; exact reconstruction and the composed crossfade bake pass. Separate support, ankle/ball and knee uncertainties are recorded. Running final retained-test and restored-runtime checks.
- 2026-11-14 19:01 [builder gpt-sol-xhigh] Correction to the preceding entry: text fixtures are added in the assigned checkout, not committed. No git commit, version change or push was made; WPO owns integration.
- 2026-11-14 19:03 [builder gpt-sol-xhigh] The independent exact-rig reference now validates the entire original 0..419 recording, including the preceding walk and fixed turn controls. k23 sole/correction/absolute maxima are 27.938/28.960/112.703 mm; k27 are 29.446/29.426/112.703 mm. Both pass every original bound. Final retained model suite: 3 passed, 1 known precision-regression failure, 1 diagnostic ignored.
- 2026-11-14 19:03 [builder gpt-sol-xhigh] Status blocked under the explicit experiment-stop rule. Audit and independent full-trajectory steps 14 and 15 are complete; default-budget recovery remains open. Final retained model tests: 3 passed, 1 precision regression failed, 1 ignored. Original runtime regression still fails at 82.455447 mm; scoped Clippy, make fmt and diff checks pass. Self-contained tests, fixtures, Try it, Handoff and rejected-source evidence are complete. No full tests, timing gates, binary build or WPO verification claimed; no runtime fix, finding closure, version, commit or push.
- 2026-11-14 19:04 [runner] builder session ran on gpt-sol-xhigh
- 2026-11-14 19:04 [runner] builder reported blocked; a re-evaluation decides whether the block is real
- 2026-11-14 19:04 [runner] 3 re-evaluations have not made it converge; handed to the orchestrator
- 2026-11-14 19:15 [orchestrator] final bounded round A (1,024-unit budget) with automatic fallback C (conventional IK), decided with Sol (Context); status changes_requested; resumed
- 2026-11-14 19:08 [runner] round 10 started for builder frontier
- 2026-11-14 19:10 [builder gpt-sol-xhigh] Read complete round 10 context and recovered the demonstrated test-only causal candidate. Checking the approved 1024-unit policy with every original cancellation constraint before runtime integration.
- 2026-11-14 19:13 [builder gpt-sol-xhigh] The 1024-unit real-policy CPU candidate passes all 660 cancellations through tick 419 with original bounds, complete continuation checks and saved continuations; 87.65 s. Integrating the demonstrated precision bake and recovery with transition work charged.
- 2026-11-14 19:20 [builder gpt-sol-xhigh] Production precision audit and all four LOD regressions pass, including the original 36 completed slope turns, swimming fade, zero-budget safety and saved crossings. The 660-case public-API cancellation matrix is progressing without a failure; full timing gates remain pending.
- 2026-11-14 19:27 [builder gpt-sol-xhigh] Option A failed the unchanged completed-turn gate after explicit feasibility rejection: 0.172006 m correction, 0.169275 m absolute motion and 0.110338 m planted drift at small-body tick 180. Per the approved automatic fallback, ending planner research and implementing option C with eight-tick blends; all evidence is retained.
- 2026-11-14 19:35 [builder gpt-sol-xhigh] Conventional grounding with eight-tick gait transitions and full contact at the planted phase passes original and restart slope scripts at all sizes: sole 0.027839 m, absolute motion 0.144952 m. All 36 completed turns pass with negligible planted drift. The complete cancellation matrix and save checks are next; correction maxima are recorded under option C.
- 2026-11-14 19:50 [builder gpt-sol-xhigh] Conventional reach audit isolates a crossfade reconstruction error: required pelvis lowering differs by 0.026568 m between baked geometry and the exact posed rig. The remaining 15 cm failures follow straightening at fade end. Added a smooth fade-clock clearance allowance instead of another solver or tuning grid; checking all original fixtures again.
- 2026-11-14 19:59 [builder gpt-sol-xhigh] All 661 cancellation runs pass with real rig contact and motion checks, saved continuation and exact eight-tick assertions: maxima 0.000000129 m sole, 0.073958 m correction and 0.144802 m absolute motion. Formatting, scoped Clippy, focused mode/model tests and animation/physics units pass. Serial single and full-island timing gates pass; cancellation timing and native captures continue.
- 2026-11-14 20:05 [builder gpt-sol-xhigh] Fixed eight-tick mode fades and saved continuations pass. Serial release gates pass: stress p95 0.008967 ms, full five-character island 0.493968 ms, simultaneous cancellation worst-case p95 0.034035 ms across all 660 cases. Fresh preflight after compilation was busy and is recorded without a quiet-machine claim. Native cancellation captures are complete; checking slope playback and golden replay next.
- 2026-11-14 20:15 [builder gpt-sol-xhigh] Inspected native slope, lift and cancellation frames and every changed reference. Refreshed only two slope frames, turn 015/045, dais 359/400, four nonflat island frames and the contact-only island dump; turn 060, all other flat images and legacy dump pins remain unchanged. Fresh gallery/island processes agree before reference comparison. Starting the required uninterrupted make test.
- 2026-11-14 20:32 [builder gpt-sol-xhigh] The same uninterrupted make test has passed all nine headless checks and both island checks, including updated references, original flat pins, fresh-process equality and the legacy-state pin. Native frames are inspected and playback is reproducible. 625 tests have passed with zero failures so far; final render/tool targets and doctests remain.
- 2026-11-14 20:35 [builder gpt-sol-xhigh] The required uninterrupted make test completed with exit 0 in 1188.99 seconds, including every workspace target and doctest, all nine headless checks, both island checks, all contact/motion/save regressions and retained reference tests. Final source retiming and WPO verification remain; no runtime changes are planned.
- 2026-11-14 20:41 [builder gpt-sol-xhigh] Final-source serial timing passes: single p95 0.008917 ms; full five-character island 0.591493 ms; simultaneous cancellation aggregate 0.034286 ms and worst-case 0.045997 ms across all 660 fixtures. Four-walker evidence is 0.061447 ms p95 and correctly skips its assertion at a busy fresh preflight. Final tables and all before/after values are recorded.
- 2026-11-14 20:41 [builder gpt-sol-xhigh] Final evidence, updated SPEC/README, native playback, changed-image list, exact Try it commands and Handoff are complete. One uninterrupted make test passes 635 tests and every final timing gate passes. Running WPO verification now.
- 2026-11-14 20:44 [builder gpt-sol-xhigh] Final WPO verification passed make lint, make build, cargo fmt check and whole-workspace Clippy; status is review. One uninterrupted make test passed 635 tests with zero failures and 47 ignored across all 72 suites. Final timing gates, inspected references, flat pins and replay pass. Runtime hashes match the completed test run; only the archived source bundle EOF was fixed. No version bump, commit, push or reviewer.
- 2026-11-14 20:44 [runner] builder session ran on gpt-sol-xhigh
- 2026-11-14 20:44 [runner] verification skipped: the builder's wpo verify passed on this tree (only the WP file changed since)
- 2026-11-14 20:44 [runner] independent review: routes of gpt models are left out (the builder's)
- 2026-11-14 20:55 [runner] reviewer session ran on claude-opus-high
- 2026-11-14 20:55 [runner] verified and review passed; done

## Re-evaluation
### After round 2 (gpt-sol-xhigh, 2026-11-12 20:04)
R1-F1 remains valid: the recorded grounding suite has eight passes and one failure, with a 16.2843 cm correction jump against the 3 cm bound. The requirements are clear; the difficulty is controlling nonlinear leg motion while preserving foot contact.

Escalate for a structural trajectory solution. Preserve all checks and the simulation/renderer split. Focus on near-full-extension transitions and foot landing, proving all three body sizes before regenerating images. Do not repeat the failed tuning grids. Moving bone evaluation into simulation remains unauthorized; the experiments do not establish that it is necessary.

DECISION: escalate frontier
### After round 3 (gpt-sol-xhigh, 2026-11-12 20:43)
Revised [WP-0057](/home/grunclepug/code/.worktrees/oxel/t3-a928b4e1-89b7bc5900d43780/docs/plan/wp/WP-0057-grounded-feet-and-turning.md:28) to put a trajectory feasibility spike before further runtime changes.

R1-F1 remains blocking: recorded evidence shows a 16.28 cm correction jump against the 3 cm limit. All acceptance criteria and the simulation/renderer split remain intact. Only Context and Steps changed; `git diff --check` passed.

DECISION: revise
### After round 4 (gpt-sol-xhigh, 2026-11-12 22:02)
R1-F1 remains blocking: the recorded runtime regression still reports a **0.162843 m correction jump**. The WP supports the reviewer, and no evidence establishes a necessary spec change.

Round 4 made useful progress with a validated CPU evaluator and partially feasible trajectories. Continue with a different solving approach:

- Search tread assignments per stance instead of freezing the baseline assignments.
- Enforce support, landing and motion limits as hard constraints; avoid another identical penalty-solver refinement.
- Focus on tall-body ticks 178/322 and normal-body ticks 391–395, including preparation and boundary continuity.

Preserve every existing bound and fixture. Require complete feasibility across both terrains and all three sizes before runtime integration or image regeneration, followed by causal runtime validation and one complete `make test`.

Inspected code and recorded logs. No files changed or tests rerun.

DECISION: continue
### After round 6 (gpt-sol-xhigh, 2026-11-14 11:27)
Revised [WP-0057](docs/plan/wp/WP-0057-grounded-feet-and-turning.md) to require slow-tick profiling and a CPU-only solver prototype before further runtime or LOD work.

R2-F1 remains upheld. All acceptance criteria, bounds and review history are unchanged. `git diff --check` passed; tests were not rerun.

DECISION: revise
### After round 7 (gpt-sol-xhigh, 2026-11-14 16:40)
Revised [WP-0057](docs/plan/wp/WP-0057-grounded-feet-and-turning.md) with a recovery spike and explicit history, safety, recovery-deadline and save/load contracts.

R4-F1 remains blocking. Only Context and Steps changed; acceptance criteria and review history are unchanged. `git diff --check` passed. Runtime tests were not rerun.

DECISION: revise
### After round 8 (gpt-sol-xhigh, 2026-11-14 17:58)
Revised [WP-0057](/home/grunclepug/code/.worktrees/oxel/t3-a928b4e1-89b7bc5900d43780/docs/plan/wp/WP-0057-grounded-feet-and-turning.md:69) to audit response-model precision before proving feasible, budgeted recovery.

R4-F1 remains blocking. Acceptance criteria and review history are unchanged. `git diff --check` passed; runtime tests were not rerun.

DECISION: revise

## Review
### Review 1, round 1 (claude-opus-high for review, 2026-11-12 19:24)
RULINGS: none. The ledger has no open findings.

FINDING R1-F1 BLOCKING crates/oxel-physics/src/walker.rs:244 (contact weight and IK blend), measured by games/demo/tests/grounding.rs:620
  Basis: I reproduced the defect on the real code path and the real data. Criterion 3 asks for "(no pops), including at a step edge and when a foot lifts", and the WP Context says "Lifting a foot over a step edge must not make the knee snap." To check it I built a scratch binary outside the repo, at `/tmp/claude-1000/-home-grunclepug-code--worktrees-oxel-t3-a928b4e1-89b7bc5900d43780/d5bc3fbc-faa9-457d-b678-5eb5658c74ec/scratchpad/popcheck`. It runs the same calls as `measure()`: the demo's `BODY` walker, the baked `SOLES` tables, the 20° box and the HALL building, then `probe_ground` and `apply_ground`. For each bone it compares the grounded pose with the clip's own pose, so the correction's per-tick change is separated from the gait's motion. Its grounded maxima match the Handoff exactly (slope 0.1277 m, stairs 0.1364 m, 2.1 m 0.1424 m), so it is the same path.
  - **Slope, 1.8 m, tick 61 (walk start):** `calf_r` moves 0.1277 m, while the clip alone moves it 0.0416 m. Grounding adds a 0.0861 m jump in one tick.
  - **Stairs, 1.8 m, tick 345 (foot landing):** the right foot's weight goes 0.427 → 0.662 in one tick under 0.34 m of lowering. The correction moves `calf_r` 0.1072 m in that tick.
  - **Stairs, 2.1 m (scale 1.167):** the correction moves `calf_r` 0.1628 m in one tick.
  - **Baseline:** the clip's own maximum motion over any bone and tick is only 0.084 m (slope) and 0.093 m (stairs) at 1.8 m.
  The 15 cm/tick bound is applied to absolute world motion, so a knee snap that adds 9–16 cm in one tick still passes. The test passes while the knee pops at walk start and on landing.
  Problem: when supported, the contact weight follows the clip's stance weight with no easing (walker.rs, `let weight = if supported { desired }`). `apply_ground` then slerps the whole thigh/calf/foot chain by that weight toward a pose that can be 30+ cm from the clip's, so a 0.1–0.2 step in weight swings the knee by about 10 cm. At walk start on the slope the IK target also jumps a few centimetres while the leg solution changes far more.
  Fix: measure what criterion 3 means. Bound the per-tick change of (grounded minus clip) bone position with a tight stated amount, for example ≤ 2–3 cm. Then smooth the cause: ease the supported weight, or blend the IK target rather than the solved rotations, so that bound holds at walk start, on landing and at all three sizes.

FINDING R1-F2 NON-BLOCKING crates/oxel-physics/src/walker.rs:418
  Basis: this changes how the camera behaves in third person, which the WP did not ask for. The Context says "When the heading changes faster than a threshold while the walker is not moving". The code doesn't check a rate. Instead, any third-person look input that leaves the camera yaw 45° or more from the body starts a turn. Before this change an idle body never turned in third person, so orbiting the camera around a standing character now turns her away from it. The gallery tour shows this. Its 420–539 orbit (`look: (-13, 1)`) was framed to show her front; `tour-539.png` now shows her side-on. Its 230–349 orbit adds up to 0.84 rad (48°), which also crosses the threshold, so the "dais" explanation in the Handoff may not be the only reason `tour-359.png` changed.
  Problem: a slow camera orbit makes the idle player character turn away from the camera. SPEC 5.15 now states this as the rule.
  Fix: keep it only if the user wants it. Otherwise trigger on the rate at which the heading changes, or on gameplay heading changes, and leave camera orbit alone.

FINDING R1-F3 NON-BLOCKING crates/oxel-physics/src/walker.rs:87
  Basis: the Rust rules say "`///` on every public item of a library, saying what it does". `TurnState` was inserted between `Walker`'s old doc comment and its struct, so `TurnState` now carries "A capsule character, the camera rig that holds its look, its heading and its gait."
  Problem: the public docs for `TurnState` are wrong.
  Fix: give `TurnState` its own doc, for example "An in-place stepping turn: a step pair of at most 90°."

FINDING R1-F4 NON-BLOCKING crates/oxel-core/src/anim_state.rs:134,171
  Basis: the Rust rules say "Avoid `as` casts that can truncate or wrap". The new code uses `time as usize`, `tick ... as f64` and `end as f64`.
  Problem: these are bounded in practice by the clamp just before them, but they break the house rule.
  Fix: use a checked conversion, or `#[expect(clippy::..., reason)]` with the reason stated.

Where I found nothing wrong:
- **IK solver and its tests:** criterion 1 holds.
- **Flat dumps:** the snapshot field is optional and only serialized when present, so flat dumps stay byte-identical. The gallery's pinned dump and the island's pin with contacts cleared are both tested.
- **Renderer:** the pose cache keys on the whole `Skinned`, ground data included, so a ground change can't reuse a stale pose.
- **Determinism:** the code uses libm, glam built with libm, no maps and no wall clock. The new walker state serializes for saves.
- **Try it:** the commands exist (`--adapter`, `--script`, `--shots`, `--dumps`, `--out`, `make run ARGS=`), and the turning script is present.
- **README:** the one-line change describes this WP's feature only. `Cargo.lock` is not touched.
- **Goldens:** I looked at the new terrain and turn images and at the old and new `tour-359` and `tour-539`. The feet sit on the ground. `ground-stairs-328` shows a deep rear-leg extension, which the Handoff notes.

ORCHESTRATOR: R1-F2 is a design decision for the user: should an idle third-person body follow the camera's orbit? It changes how the gallery tour's orbit shots frame her.
ORCHESTRATOR: the runner skipped verification because the builder's `wpo verify` passed, and that verify omits `make test`, as the builder logged. One full `make test` was killed with exit 143, and the rest passed only across split runs. Criterion 6 ("`make test` pass[es]") should be shown by one complete run before merge.
ORCHESTRATOR: the scratch experiment left build output in `target/popcheck` (gitignored). `make sweep` or a manual removal clears it.

VERDICT: CHANGES_REQUESTED
### Review 2, round 4 (claude-opus-high for review, 2026-11-13 22:52)
RULING R1-F1 RESOLVED: I re-ran the runtime regression within the scope the owner approved (slope only): `cargo test -p oxel-demo --test grounding -- terrain_correction_does_not_pop slope_pause --nocapture` gives 2 passed in 381.75 s. The worst values at 2.1 m are sole 0.027087 m, absolute motion 0.113425 m/tick and correction 0.027609 m/tick. With the pause/restart they are 0.027091 / 0.113425 / 0.027624. All of these match the Handoff. The 3 cm correction assertion is still in `terrain_correction_does_not_pop`. The stair half of the finding moved to WP-0082 by owner ruling and is kept as ignored tests. The new planner that fixes this is what causes R2-F1 below.

FINDING R2-F1 BLOCKING crates/oxel-physics/src/walker.rs:1404 (contact_planner::probe / plan, called each tick from games/demo/src/island.rs:288 and games/demo/src/lib.rs:1288)
  Basis: I reproduced a defect on the real code path and the real data. SPEC section 2's frame budget gives "Input sampling and one simulation tick | 2.0 ms". I ran `target/release/oxel-demo headless --island --script games/demo/tests/scripts/island.input.ron --profile --out <scratch>` with the release binary built at 17:26, after the final source edits, on an RTX 4080. Result: `tick 1200  mean 16.279  p50 16.291  p95 22.591  p99 26.520  max 185.620  budget 2.0 … OVER`. The base commit 0d4390a05e88, built from `git archive` into scratch with the same command, script and machine, gives `tick 1200  mean 0.072  p50 0.064  p95 0.122  max 5.899`. That makes one character's simulation tick about 226 times slower, and it is now 8 times the whole tick budget.
  Problem: on non-flat ground the planner runs every tick for each walker. Each run steps a copy of the capsule controller through 16 forecast ticks and casts rays. It then runs up to 80 outer iterations. Each iteration builds central-difference Jacobians (8 DOF × 2 evaluations of `local`/`edge` × 17 ticks, each call allocating a `Vec`) and a 45-iteration primal-dual QP, followed by a 16-step line search. At 16.3 ms per tick plus rendering, a windowed island can't hold 60 Hz: it falls behind and hits the 4-catch-up clamp. Every extra grounded character (NPCs, barrow's cast) adds about the same cost again. No test or document records this cost. `docs/grounding-trajectory.md` and the Handoff report only accuracy.
  Fix: bring the island's tick back within the 2.0 ms budget, with headroom for several characters, without loosening the 3 cm / 15 cm bounds. Options: analytic gradients, no allocations in `local`/`edge`, warm-started single-pass QP, fewer forecast ticks or a coarser forecast, skipping the solve when the warm start is already feasible. Record the island `--profile` tick numbers before and after in `docs/performance.md`.

FINDING R2-F2 NON-BLOCKING crates/oxel-physics/src/walker.rs:1489
  Basis: the WP Context says "The correction must not pop". I ran a scratch probe outside the repo that replays `games/demo/tests/scripts/island.input.ron` through `SimRunner<Island>`, poses her with and without `Skinned.ground`, and measures each bone's per-tick change in correction, the same metric as criterion 3. Worst result: 0.0580 m at tick 469, `ball_l`. Ticks over 3 cm: 452 (0.050 `ball_r`), 469 (0.058), 500 (0.037), 520 (0.047) and 524 (0.031, `calf_r`, after a planner→fallback switch at 521). The walker is in `Swimming` mode there, with `grounded: true`, still playing the sprint clip, and foot weights stepping 0→1 in one tick. Her legs are underwater in `island-0420`, so this is non-blocking.
  Problem: `plan`'s final residual is discarded (`let (p, _) = plan(...)`), so an infeasible solve is used silently. Swapping from the planner (`shape: Some`) to `probe_ground` (`shape: None`) also switches the renderer between two correction models with no blend, and the swap back seeds the planner with a zero response.
  Fix: skip grounding while the swimmer isn't `Walking`/`Wading`, or fade it out. Fall back gracefully when the plan stays infeasible, and blend across planner↔fallback switches.

FINDING R2-F3 NON-BLOCKING crates/oxel-physics/src/walker.rs:131,484
  Basis: SPEC 5.15 (this change) says "larger requested changes chain pairs independently of subsequent camera orbit".
  Problem: a chained pair only starts when the remaining change is at least 45°. So a 120° request ends after one 90° pair, 30° short of the requested heading, and a 130° request ends 40° short. `request_turn` also drops any new gameplay heading while a turn is running.
  Fix: finish the remainder of a chain whatever its size, or say in the SPEC that the body stops within 45° of the request. Store a new target during a turn instead of ignoring it.

FINDING R2-F4 NON-BLOCKING crates/oxel-physics/src/walker.rs:1759
  Basis: house rule: "no `unwrap()` outside tests… A panic means a bug, never bad input."
  Problem: `assert!(divisor.abs() > 1e-14, "singular damped trajectory solve")` runs in simulation code every tick. A NaN reaching the QP (for example a degenerate leg-reach entry, or a `slack`/`dual` blow-up) fails the assert because `NaN > x` is false, and the game simulation panics.
  Fix: return no correction (or keep the previous one) for a non-finite or singular solve, instead of asserting.

FINDING R2-F5 NON-BLOCKING games/demo/build.rs:11
  Basis: the WP Goal says "Every game with skinned walkers gets this."
  Problem: the sole/leg-reach bake (about 80 lines) lives only in the demo's `build.rs` and hard-codes the body named "woman". barrow, or any game with a second rig, would have to copy it, and every animation is baked against that one rig.
  Fix: move the bake into `oxel-anim` (for example `bake_sole_tracks(&AssetSet, BodyId) -> String`) and call it from the game's build script.

Where I found nothing wrong:
- **Snapshot and dumps:** `GroundShape` is 128 bytes as claimed (6 + 10 f64). `Walker.turning`, `Player.ground` and `Islander.ground` are skipped when `None`, so flat dumps stay byte-identical. The forecast's `Character::step` only queries the physics (`move_with` is query-only), so it has no side effects on the simulation.
- **Changed and new goldens:** I looked at `ground-slope-100` and `island-0420`. Feet are planted on the slope, and her legs are hidden in the water.
- **Determinism:** the simulation math uses libm and glam built with libm, with no maps and no wall clock.
- **`make test`:** the log `.orchestration/tasks/grounding-slope-make-test.log` exists and has no `FAILED` results.
- **Try it:** the commands and flags exist (`--island`, `--script`, `--shots`, `--dumps`, `--out`), and so do `turning.input.ron` and the `Turn` action.
- **README and Cargo.lock:** the README's one-line change covers only this feature. `Cargo.lock` is untouched, and the new `oxel-anim` build-dependency is a workspace crate.
- **SPEC:** the 5.15 and 10 text matches the code (60 cm cap, 35° tilt, 45° threshold, 60-tick pairs, orbit leaves an idle body alone), apart from R2-F3.

ORCHESTRATOR: SPEC section 2 says budgets are "checked by hand … at the end of each milestone", and CI doesn't gate on timings. That is why this cost went unnoticed through rounds of review. Consider making a tick-cost check for character grounding part of this WP's acceptance, for example the island `--profile` tick p95 within 2.0 ms on the development machine.

VERDICT: CHANGES_REQUESTED
### Review 3, round 6 (claude-opus-high for review, 2026-11-14 15:46)
Review 3 of WP-0057 requests changes. R2-F1 is resolved: I re-ran both timing gates and they pass. But a turn started on a slope makes the knee and foot jump 14–32 cm in one tick, which I raise as blocking R3-F1. I changed no repository files. The only thing I built was a scratch check outside the repo, and I deleted its build output.

RULING R2-F1 RESOLVED: I re-ran the gates in release. Load average was 28–47 at the time, so the machine was busy, not quiet.
- **Single walker:** `cargo test --release -p oxel-demo --test grounding single_walker_grounding_cost -- --ignored --nocapture` gave mean 0.230739, p50 0.192383, p95 0.704070, p99 1.476108, max 5.384561 ms. That passes.
- **Island, player plus four walkers:** `cargo test --release -p oxel-demo --test grounding_cost island_with_four_grounded_walkers_cost -- --ignored --nocapture --test-threads=1` gave mean 1.012918, p95 1.615403 ms. All selected walkers were fully planned for 854 ticks, and 5 walkers had slope correction. That passes.
- **Criterion 7:** both gates are within 2.0 ms, and `docs/performance.md` records before and after numbers that match mine.
- **Player work budget:** a re-run of `stress_conic_diagnosis` shows the player alone needs more than the default 128 work units only at startup tick 1 (372 units). The largest elsewhere is 105, so the budget does not starve the planned player on this path.
- **Four-walker guard:** `four_walkers_budgeted_grounding_cost` measured p95 2.035035 ms at load average 47 and failed its assert. It is not one of criterion 7's two workloads, and the load was too high to count as a quiet-machine result. See the orchestrator note below.

FINDING R3-F1 BLOCKING crates/oxel-physics/src/walker.rs:229
  Basis: I reproduced a defect on the real code path and the real data. It conflicts with the WP Context, "The correction must not pop", and with its step "Handle infeasible plans and non-walking modes without correction discontinuities; verify planner/fallback switches against the unchanged motion bounds". I built a scratch binary outside the repo, at `<scratchpad>/turnslope`, against this checkout's crates and run with `cargo test --release --manifest-path <scratchpad>/turnslope/Cargo.toml`. It uses the same setup as `measure_script`:
  - the 20° box from the acceptance tests, the demo `BODY` at 1.4, 1.8 and 2.1 m, and `SOLES`;
  - `Walker::probe_animation_ground`, then `sample_state`, `apply_ground` and `compose` on the real MPFB rig;
  - a toggle to third person, then `Walker::request_turn(facing ± 90°)`, either while idle (tick 120) or after walking ticks 60–150 (tick 200).
  It measures each bone's per-tick change in body-frame correction (grounded minus clip), the criterion-3 metric. Results:
  - **After walking, at turn start (tick 200):** `ball_l`/`foot_l` correction jumps 0.212/0.220 m at 1.4 m, 0.265/0.275 m at 1.8 m and 0.307/0.318 m at 2.1 m. Absolute motion is 0.216–0.312 m.
  - **Idle, at turn end (tick 180):** `calf_r` (or `calf_l` for a −90° turn) correction jumps 0.137 m at 1.4 m, 0.179 m at 1.8 m and 0.212 m at 2.1 m.
  The bounds are 0.03 m for correction and 0.15 m for absolute motion.
  Problem: when `turning.is_some()`, `probe_animation_ground_lod` calls `clear_grounding()` and returns `probe_ground`'s target-IK pose (`shape: None`) in the same tick. When the turn ends, it goes straight back to the planner (`shape: Some`). Neither switch goes through the 32-tick `blend_fallback` transition that other planner/fallback switches use. The knee and foot snap whenever a game requests a turn on a slope, and SPEC 5.15 offers that to any grounded third-person walker. Every turn test (`posed_turns_keep_planted_feet_in_place`, `turning_frames_match_goldens`, the turn-chain tests) runs on flat ground, so nothing catches it.
  Fix: route the start and end of a turn through the same bounded LOD transition, or make turn targets relative to the planned shape. Then add a test on the 20° slope at all three sizes that checks the 3 cm correction and 15 cm absolute bounds.

FINDING R3-F2 NON-BLOCKING games/demo/tests/grounding_solver.rs:51
  Basis: the WP's diagnosis step asks for a reproducible slow-tick record, and `docs/grounding-solver.md` ("Unchanged solver") gives `stress_solver_diagnosis` as the command that reproduces the 16.3 ms numbers for the unchanged solver.
  Problem: `stress_solver_diagnosis` and `stress_conic_diagnosis` both call `diagnose(Some(0.000001))`, so both run the new conic solver. I ran it: no tick takes more than 5 outer iterations, unlike the documented 58–66. The documented command no longer reproduces the unchanged-solver figures, and the `grounding-solver-diagnosis` make target runs the same new-solver path.
  Fix: make `stress_solver_diagnosis` call `diagnose(None)` (the reference half-space path), or correct the doc's reproduction command.

FINDING R3-F3 NON-BLOCKING crates/oxel-physics/src/walker.rs:1759
  Basis: SPEC 5.15 (this change) says "The default budget is 128 deterministic work units per tick, counting forecast construction, convex factorization, splitting sweeps and nonlinear trials".
  Problem: `blend_fallback`'s response projection calls `conic_step(..., &mut 0, 64)`. It can run up to 6 × 64 splitting sweeps per walker per tick that are never charged to the policy. This includes walkers on the cheap path, so their cost is not bounded by the budget.
  Fix: thread the request's work counter into this projection and charge it, or state in the SPEC that cheap-path projection is outside the budget.

Where I found nothing wrong:
- **Determinism:** the new simulation code has no `HashMap` or `HashSet`, no wall-clock calls and no banned std transcendentals. The diagnostics clock exists only under `cfg(test)`. Unit tests default to the production conic path.
- **`GroundingPolicy`:**
  - Ranking uses squared distance with `EntityKey` ties, ignores candidate order, and keeps range and dwell hysteresis.
  - Saving keeps focus, ranks, `remaining` and `cursor`. `DemoSave` stores it.
  - The `grounding_policy.rs` and `grounding_lod.rs` tests cover criterion 8's cases at all three sizes: rank and range crossings, ties, promotion during swing, demotion, budget exhaustion, inactive modes and 5 saved continuations.
- **R2-F2, R2-F3, R2-F4:**
  - Grounding fades outside Walking/Wading.
  - Non-finite input returns no correction instead of panicking; there is no assert in production.
  - A turn chain finishes any remainder, and a heading requested mid-turn becomes the next target.
- **Snapshot:** the new fields are optional and skipped when absent. The island dump with grounding cleared still matches its pinned pre-grounding dump.
- **Changed goldens:** I looked at `ground-slope-100` and `island-0780`; the feet are planted and the legs are hidden in water. The changed goldens are named across the handoffs.
- **README:** the change covers only this feature and its make targets.
- **Cargo:** `Cargo.toml` adds only workspace crates as build dependencies, and `Cargo.lock` is untouched.
- **Try it:** every make target, test name and flag exists.
- **`make test`:** `.orchestration/tasks/round7/workspace-test-status.json` records `exit_code: 0` with its log.

ORCHESTRATOR: the standalone `four_walkers_budgeted_grounding_cost` guard sits right at its limit: 2.035 ms p95 at load average 47 here, against the builder's 1.646 ms. Its assertion makes `make -C games/demo grounding-budget` fail on anything but a quiet machine. Consider whether this retained guard should be part of acceptance, since criterion 7 names only the single-walker and island workloads, and both pass with margin.

VERDICT: CHANGES_REQUESTED
### Review 4, round 7 (claude-opus-high for review, 2026-11-14 16:34)
Review 4 of WP-0057 requests changes. R3-F1 is fixed for the cases it named. But when walking cancels a turn on a slope, the grounding freezes and never recovers, which I raise as blocking R4-F1.

I changed no repository files and the working tree is as it was. The only thing I built was a scratch check outside the repo, and I deleted its build output (615 MB).

RULING R3-F1 RESOLVED: I re-ran `cargo test --release -p oxel-demo --test grounding_lod slope_turns_start_and_finish -- --nocapture` and it passed (1 passed, 3.55 s). The worst values match the Handoff: correction 0.028960 m (tick 90, `calf_l`, 2.1 m), absolute motion 0.112703 m, planted drift 0.022666 m and sole error 0.026386 m. Both cases from the review now stay within bounds:
- **Idle turn start (tick 120):** correction is at most 0.02384 m.
- **Post-walk turn (tick 200):** the worst correction moves to walk start (ticks 68–90), and none comes from the turn.

The test covers both entry modes, ±90/130/180°, all three sizes and saved continuations, and it asserts a return to feasible planning. In a separate scratch check, turns requested during the walk-to-idle crossfade (ticks 150–170, ±90/180°) and retargets mid-turn stay within 0.028960 m and 0.112703 m.

FINDING R4-F1 BLOCKING crates/oxel-physics/src/walker.rs:1858 (`blend_fallback` returns `previous`), reached through the turn-cancel path at walker.rs:773 and the LOD transition at walker.rs:297–368
  Basis: I reproduced a defect on the real code path and the real data. It breaks criterion 8: "planned walkers still meet criteria 2 and 3; no posed bone jumps more than the criterion-3 bound across a switch". It also breaks the WP step "Handle infeasible plans and non-walking modes without correction discontinuities; verify planner/fallback switches against the unchanged motion bounds". The trigger is SPEC 5.15's own rule (this change), "Movement, loss of support or first-person mode cancels the turn".
  - **Setup:** a scratch crate outside the repo, at `<scratchpad>/turnedge/tests/edge.rs`, built against this checkout's crates. It is run with `cargo test --release --manifest-path <scratchpad>/turnedge/Cargo.toml -- --nocapture`. It copies `slope_turns_start_and_finish_without_correction_pops` exactly: the 20° box, `BODY` scaled to 1.4/1.8/2.1 m, `SOLES`, `probe_animation_ground`, then `sample_state`/`apply_ground`/`compose`, with the same correction and absolute metrics. The only change is that walking resumes at tick 200+k during a turn requested at tick 200, after the same 60..150 walk.
  - **Over the bounds (5 of 45 cases):**
    - 1.8 m, −90°, k=45: correction 0.058672 m (tick 267, `ball_l`).
    - 2.1 m, +90° and 180°, k=5: 0.035495 m (tick 209, `foot_r`).
    - 2.1 m, −90°, k=45: 0.082455 m (tick 267, `ball_l`).
    - 2.1 m, −90°, k=59: 0.065950 m (tick 281).
  - **Trace of the 2.1 m, −90°, k=45 case:**
    - From tick 252 to the end of the run (tick 419), the published `GroundPose` is identical every tick, with lowering stuck at 0.0620.
    - `ground_lod` reaches progress 32 at tick 276 and stays `Some(32)`; it never clears.
    - During the remaining 70 ticks of walking the body climbs from 1.11 m to 1.75 m. Correction jumps of 4–8 cm recur (ticks 253, 266–267, 272–275, 292, 300, 315).
    - The lower foot's ball sits up to 0.1459 m off the slope (tick 277). The same harness with no turn gives 0.026 m.
  - **Control:** walking on the slope with the body starting at −0.8/−1.17/±1.57 rad, or while the camera orbits at ±0.01–0.02 rad/tick, stays at or below 0.028960 m correction and 0.118868 m absolute. So the freeze is specific to turn cancellation.
  Problem: when a slope turn is cancelled by movement, the LOD transition begins from the turn's fallback history. When no admissible target, bisection or projection exists, `blend_fallback` returns `previous` unchanged. Nothing bounds how long that can go on. Each later tick measures against the same stale response, so the pose stays frozen and `reached` never becomes true. The walker loses grounding for the rest of the run while still publishing stale contacts. The new test only lets a turn run to completion, so this path is untested.
  Fix: give the "retain previous" branch a way out, for example a bounded fade toward the cheap or neutral correction after a tick or two, instead of freezing. Then add the turn-cancelled-by-walking case (k = 5..59, ±90/180°, all three sizes) to the slope-turn regression, with the 3 cm correction and sole bounds, the 15 cm absolute bound and an assertion that `ground_lod` clears.

Where I found nothing wrong:
- **Four-walker guard:** `four_walkers_budgeted_grounding_cost` checks quiet machine conditions first. It reads `/proc/stat` for one second plus the load average, and asserts 2 ms only at ≤25% CPU activity and load ≤25% of CPUs; otherwise it prints the numbers and skips the assertion. That matches the coordinator's 15:48 note. The single-walker and island assertions are unconditional.
- **R3-F2:** `stress_solver_diagnosis` calls `diagnose(None)`, and `grounding-solver-diagnosis` runs that test.
- **Make targets:** each test filter selects only its intended test (`four_walkers_grounding_cost` does not match the budgeted one).
- **README:** the entries at lines 254–258 cover only this feature's targets.
- **SPEC 5.15:** the turning text matches the code (remainder chaining, queued heading, cancellation).
- **Try it:** every test name and make target exists, and `slope_turns_start_and_finish` passed.
- **Determinism:** the turn-path additions (`TurnState.clearance`, captured footprints) use libm and physics ray casts only. `clearance` is skipped when absent, and the saved continuations in the test match tick for tick.

ORCHESTRATOR: R3-F3 (the fixed-size transition projection is not charged to the work budget) is still unaddressed by choice and stays non-blocking. The R4-F1 fix touches the same projection, so it is a good moment to charge it or say in the SPEC that it is outside the budget.

VERDICT: CHANGES_REQUESTED
### Review 5, round 10 (claude-opus-high for review, 2026-11-14 20:55)
Review 5 of WP-0057 passes. R4-F1 is resolved. I found no new blocking findings, only four non-blocking ones. I changed no repository files. My one test run relinked `target/release/oxel-demo` from the same sources, and the scratch files are in `/tmp/claude-1000/-home-grunclepug-code--worktrees-oxel-t3-a928b4e1-89b7bc5900d43780/de8cee43-0cd9-4c89-aa36-4d304081f6dd/scratchpad/`.

RULING R4-F1 RESOLVED: The defect it named no longer exists. The planner, `blend_fallback` and its "retain previous" branch are gone from the runtime. Every grounding transition now ends on its eighth tick (`crates/oxel-physics/src/walker.rs:320-403`).
- **Re-run:** `cargo test --release --locked -p oxel-demo --test grounding_recovery cancelled_slope_turn -- --nocapture` passed (1 passed). It covers 661 runs: all sizes, both signs of 90° and 180°, k=5..59, through tick 419.
- **Maxima:** sole about 1e-7 m, absolute motion 0.144802 m, correction 0.073958 m. These match the Handoff exactly.
- **What the test asserts:**
  - the elapsed transition count on each of the first seven ticks after ticks 60, 150, 200, 200+k and 320;
  - that no transition is still running after its deadline, and that `ground_transition` is cleared at the end;
  - that saves at 199, 201, 216 and 232 (+k) give identical walkers and contacts on every later tick.
- **Why the old freeze cannot return:** the stale-contact freeze lost support by 14.6 cm. Contact is now measured against real support under the posed ball, so that failure would now trip the 3 cm assertion.
- **The 3 cm correction-motion bound:** the approved option-C fallback replaced it. Criteria 3 and 8 now ask for eight-tick blends, recorded maxima and inspected playback, and the change meets them.

FINDING R5-F1 NON-BLOCKING crates/oxel-core/src/anim_state.rs:53 (also walker.rs:143-148, 209-224, 428-436, 523-526; games/demo/build.rs:48-57; games/demo/src/lib.rs:502, 1293-1312; games/demo/src/island.rs:179-257)
  Basis: The code baseline asks for "simple, explicit, deterministic code", and option C ends planner research on this path. Yet the runtime crates and the demo still carry the retired planner's API and state, which now does nothing:
  - `GroundingPolicy` runs `begin_tick` and `charge` every tick (allocating Vecs), and `DemoSave` persists it.
  - `GroundingRequest.planned` and `work_limit` are ignored. `GroundingResult.work` is always 0 and `forecast_feasible` is always false.
  - `Walker.ground_plan` and `ground_lod` are always `None`, and `record_grounding_movement` has no effect.
  - The `GroundPose.shape` branch of `apply_ground` cannot be reached at runtime.
  - `bake_ground_motion` bakes a 6,125-row `MOTION` table into every demo build. The generated `soles.rs` is 2.5 MB.
  - `TurnState.clearance` costs two ray casts but is only used as a flag (`let _ = clearance;`).
  - `ground_mode` is an `Option<u8>` holding the magic values 0, 1 and 2.
  Problem: Games such as barrow see request fields and a policy that look meaningful but do nothing. The save format now carries planner state that a follow-up WP will have to migrate.
  Fix: Move the legacy types, metric bake and policy into the test-support reference (`crates/oxel-physics/tests/support/`), drop them from `DemoSave` and the island, and make `ground_mode` an enum.

FINDING R5-F2 NON-BLOCKING crates/oxel-physics/src/walker.rs:342-396
  Basis: Criterion 3 says transitions "blend over exactly eight ticks". The blend covers sole x/z, normal and yaw, but not the rest of the correction:
  - Contact weight in an active transition is taken straight from the new candidate (it is blended only when inactive, line 374).
  - Pelvis lowering takes the 1.5 cm ease and then `.max(reach)`, so the reach floor can override it.
  - The builder's own log shows the effect at walk start, tick 61, `calf_r`, inside the transition: 72.242 mm one-tick correction at 2.1 m and 61.9 mm at 1.8 m. That is R1-F1's original location and size. The 73.958 mm maximum comes from a cancellation run.
  - I inspected the native frames `slope-058..064` (1.8 m walk start) and `cancel-2.1-45-243..250`. Motion is continuous and I saw no snap, so criterion 3's inspection holds for what was captured.
  Problem: The playback does not cover the tallest body's walk start or the pause/restart at ticks 150–151, where the recorded maxima occur. The SPEC wording "fixed eight-tick blend" also overstates what the code blends.
  Fix: Add 2.1 m walk-start and restart windows to `grounding-playback`, and either ease the contact weight within the transition or say in SPEC 5.15 that weight and the reach floor are not part of the eight-tick blend.

FINDING R5-F3 NON-BLOCKING crates/oxel-physics/src/walker.rs:362-370
  Basis: The re-probe inside a transition sets sole height to raw support plus the authored height. `probe_ground` instead subtracts the controller's skin clearance `reference` (lines 464-473 and 569), and that clearance can reach 2.5 cm (the controller offset is 0.02 m, `lib.rs:187`).
  - On flat ground, every active transition therefore pulls the foot down by the gap. On the first tick after it ends, `probe_ground` lifts it back in one step, because the 4 cm/tick clamp allows it.
  - I confirmed the mechanism on the real gallery turning script: `oxel-demo headless --script turning.input.ron --dumps 58..75,116..135`. `height_offset` is -1e-4 m on ticks 61–68 and 121–128 (inside transitions) and 0 at tick 69.
  - Here the gap is only 0.1 mm, so it is invisible.
  Problem: When a walker sits at the controller's 2 cm offset, as `controller_clearance_variation_on_flat_ground_needs_no_pose` assumes, each flat-ground turn or gait transition ends with a 2–2.5 cm one-tick foot lift.
  Fix: Apply the same `reference` correction in the transition re-probe, sharing one helper with `probe_ground`.

FINDING R5-F4 NON-BLOCKING crates/oxel-physics/src/walker.rs:280-291
  Basis: The turn-preparation reserve applies on perfectly flat floors. In the gallery dumps, pelvis lowering eases from 0.01375 m to 0.04 m over ticks 61–68 and holds 0.04 m through the whole turn. It then falls back to 0.01 m by tick 125 and to none at tick 129. SPEC 5.15 documents this, so it is not spec drift.
  Problem: Every flat-ground turn crouches about 4 cm, though nothing needs extra reach there. That crouch is why `ground-turn-015` and `ground-turn-045` changed.
  Fix: Apply the crossfade and turn-preparation reserve only while terrain correction is active (support that is not flat).

Where I found nothing wrong:
- **Final test run matches the tree:** the sha256 hashes of `walker.rs`, `anim_state.rs` and `grounding.rs` match `final-runtime-hashes.json`. `workspace-test-status.json` records exit 0 for `make test` (635 ok). Every grounding, turn, slope, island and golden test is listed as ok in that log.
- **Criterion 1:** the unit tests cover reaching within 1 mm, the knee staying in the leg's plane and bending forward, the straight-leg clamp out of reach, and the pelvis using the lower foot up to its limit.
- **Criteria 2 and 4:** posed balls are measured against physics support. The slope turn and flat turn tests assert drift ≤ 5 cm (flat turn: 0.005516 m).
- **Criterion 5:** `Skinned.ground` is not serialized, and the new `Walker` fields are skipped when `None`; flat ground clears them all. `gallery_simulation_keeps_the_pinned_dump` passes. I compared old and new `tour-400`: it is the dais stance plus a carried-light change. `island-0420` changes only in the strip `y=97..141`.
- **Criterion 7:** the timing logs match `docs/performance.md`:

  | Workload | p95 (ms) |
  |---|---|
  | Single walker | 0.008917 |
  | Full island | 0.591493 |
  | Simultaneous cancellation | 0.034286 (worst case 0.045997) |
  | Four walkers, busy preflight | 0.061447, assertion correctly skipped |

- **Determinism:** the new code uses libm and glam math only, with no maps and no wall clock. Saves are checked before, during and after transitions and turns.
- **SPEC and README:** the text matches the code: 60 cm cap, 35° tilt, 45° threshold, 60-tick pairs, eight ticks, and the 1 cm + 3 cm reserve. Every make target and Try it command exists.

ORCHESTRATOR: Under option C there is no numeric per-tick correction bound left. The recorded walk-start maximum (72 mm at 2.1 m) is about the size of R1-F1's original 86 mm pop, and only inspection now guards it. The owner may want to know this when the WP merges.

ORCHESTRATOR: Three follow-ups need WPs: the planner research, R2-F5 (moving the sole bake into `oxel-anim`), and R5-F1's legacy-API cleanup, which would fit with the bake move.

VERDICT: PASS

## Try it

From the main checkout after merge:

```sh
cargo test --release -p oxel-demo --test grounding -- terrain_correction_does_not_pop slope_pause --nocapture
cargo test --release -p oxel-demo --test grounding_lod --test grounding_recovery -- --nocapture
make -C games/demo grounding-single-budget
make -C games/demo grounding-island-budget
make -C games/demo grounding-cancellation-budget
make -C games/demo grounding-playback
make run ARGS="headless --island --adapter software --script games/demo/tests/scripts/island.input.ron --shots 240,420,780,1200 --dumps 1200 --out target/ground-island"
make run ARGS="headless --adapter software --script games/demo/tests/scripts/turning.input.ron --shots 60,75,90,105,120,195,225,255,285 --dumps 300 --out target/ground-turn"
```

Open `target/grounding-playback/index.html`: the 11 native-resolution
sequences show walk start, foot lift and three turn-cancellation cases,
including entry and stop transitions. Play once at 60 ticks/s or step the
frames. Feet stay supported while gait, turn and inactive-mode corrections
blend over eight ticks. The tests keep the original 3 cm planted contact
and 15 cm absolute-motion assertions at every body size and save checkpoint;
correction maxima are printed under the approved option-C acceptance.

Run timing targets serially. All walkers now use conventional probes; no
planner selection or numerical work budget is active. Camera orbit leaves
an idle third-person body alone; only an explicit gameplay heading requests
a stepping turn. Stair experiments remain ignored WP-0082 evidence.

## Handoff

Round 10 implementation (2026-11-14, request 3f209cf91c5edfbfc4082cd040e51094):

* The approved option-C fallback is active. The 1,024-unit CPU candidate
  passed all 660 cancellations, but its integration failed the completed-turn
  feasibility gate: small-body tick 180 measured 172.006 mm correction,
  169.275 mm absolute motion and 110.338 mm planted drift after rejecting an
  infeasible projection. This triggered the automatic fallback; no new user
  decision or planner research was requested. Criteria and active steps above
  reflect the already-approved fallback, preserving every original physical
  fixture and continuation. `docs/grounding-planner-round10.json`, the physics
  test-only planner reference, existing text recordings and CPU reference
  retain the research evidence for the follow-up.
* Runtime grounding uses foot support probes, eased pelvis lowering,
  end-effector blending before two-bone IK, swing release and 35-degree tilt.
  There is no runtime forecast, numerical solver, projection or planner LOD.
  The legacy request/policy/history types remain for the recorded reference;
  conventional probes ignore selection and clear planner history. R3-F3's
  uncharged projection no longer exists in runtime. R2-F5's shared bake
  extraction remains the approved follow-up.
* Eight-tick transitions retain the published correction and its authored
  markers, letting the gait advance while the correction changes. Final sole
  positions are re-probed. Transition source, marker history, elapsed ticks,
  clip and support mode serialize. Explicit tests require all first seven
  ticks and completion on the eighth, including interrupted transitions;
  restored walkers and contacts agree at every subsequent tick.
* The conventional spike measured up to 26.568 mm of crossfade reach error.
  Current reach supplies a pelvis floor with 10 mm compression, plus a smooth
  allowance of up to 30 mm during crossfade and eight-tick turn preparation.
  This prevents late straightening and a first-cancellation clearance jump.
  These are scalar baked-geometry computations; bones stay in the renderer
  and test harness. No simulation input depends on future input or rendering.
* Original and restart slope scripts, all 36 completed turns and the complete
  660 cancellation matrix pass. Across 661 cancellation runs, maxima are
  0.000129 mm sole error, 73.958 mm correction and 144.802 mm absolute motion.
  Contact and absolute-motion limits remain 30/150 mm throughout. Saves
  before/during/after cancellation and inactive-mode fades pass. The retired
  planner bake-reserve and rotation-blend trajectory-equivalence regressions
  are explicitly ignored; active IK, real-rig physical assertions, flat pins
  and replay tests remain. Contact and absolute-motion bounds are preserved;
  the correction-motion criterion changed only under the approved fallback.
* Serial release measurements pass all 2 ms p95 assertions: stress single
  0.008917 ms; full five-character island 0.591493 ms; two-walker cancellation
  aggregate 0.034286 ms, worst individual case 0.045997 ms. P99/max and the
  busy preflight are recorded in docs/performance.md. No quiet-machine claim
  is made from that preflight. The full island retains the original 1,200-tick
  script and all five sloped walkers; the simultaneous test covers all 660
  size/sign/offset combinations.
* Inspected native-resolution frames at walk start, lift and the reported
  cancellation boundaries. `grounding-playback` produces 151 measured frames
  and an 11-sequence standalone player. Refreshed and inspected exactly:
  `ground-slope-045/100.png` (conventional grounded stance),
  `ground-turn-015/045.png` (eased pelvis and target IK), `tour-359/400.png`
  (dais contact and carried-light displacement), and
  `island-0240/0420/0780/1200.png` plus `island-1200.ron` (land/water
  correction and saved contact state). `ground-turn-060.png`, all other
  gallery/flat images, original orbit framing, island start/swimming images
  and pre-existing dump pins remain unchanged. Gallery and island fresh
  processes agree before reference comparisons; the legacy island-state pin
  passes after clearing grounding alone.
* One uninterrupted final `make test` passed with exit 0 in 1188.99 s:
  635 passed, zero failed, 47 ignored across 72 suites, every workspace target
  and doctest. All nine headless checks, both island checks, flat pins,
  fresh-process replay, carried-light alignment, all-size physical checks,
  660 cancellations and saved continuations pass. Exact logs, PID and exit
  status are in `.orchestration/tasks/r10-final/workspace-test-status.json`
  and `workspace-test.log`. Scoped Clippy and formatting passed. Final-source
  serial retiming passed all three acceptance assertions; the supplementary
  four-walker preflight stayed busy and correctly skipped its assertion.
  Final WPO verification passed make lint, make build, formatting check and
  whole-workspace Clippy, and set status to review. The configured verifier
  omits make test; the uninterrupted explicit run above supplies that gate.
  Its only fixer change added an EOF newline to the archived source bundle.
  Runtime hashes match the completed workspace run. No version bump, commit,
  push or reviewer was started.

Round 9 precision and budget spike (2026-11-14, request bb17c4660dab80bc00a2de6aaf2266c7):

* R4-F1 remains open. Stopped under the explicit three-unproductive-experiments
  rule after dual retention, the full splitting-relaxation grid and active-box
  refinement repeated the default-budget continuation failure. This is not a
  necessary SPEC-change claim or a request for simulation bone evaluation.
  No functional runtime change is retained; formatting only reflows existing
  source. No image, version, dependency version, commit, push or review change.
* The model audit is now self-contained in `grounding_model.rs`, with complete
  0..419 text recordings for tall negative k=23 and k=27 under
  `games/demo/tests/fixtures`. It distinguishes consecutive correction error,
  support-height error including horizontal slope displacement, ankle motion
  and knee-metric error. The old bake's consecutive knee error reaches
  8.817 mm; ankle/ball errors reach 3.540/3.985 mm, while support uncertainty
  is only 0.910 mm. The final k=27 candidate has its own audit. The preserved
  2 mm motion-reserve regression deliberately fails on the current bake.
* Exact geometry reconstructs the renderer below 0.11 micrometre. A composed
  crossfade bake sampled every clip tick and one eighth of the fade meets a
  measured 1 mm reserve at all three sizes. Wider 2/4/8-tick sampling fails
  the corresponding reserves. The independent knee-metric error is below
  0.010 mm in passing policy cases, including inactive IK plane bias. The new
  `ron` dev-dependency uses the existing approved workspace version solely
  to read the text fixtures; Cargo.lock adds only that existing dependency
  edge. No crate version is added or changed.
* The independent whole-sequence constrained reference finds supported,
  motion-bounded continuations for both difficult windows with original turn
  controls fixed. `grounding/recovery_reference.rs` evaluates the actual rig
  and final-sole physics, with the original walk, cancellation and tick-419
  continuation. Its numerical helper is test-only. The half-angle turn
  preparation experiment was rejected, so no turn-input change is proposed.
* A test-only causal table candidate passes all 660 size/sign/k=5..59 cases,
  the 36 completed turns, saved continuations, the 60-tick deadline and full
  recovery-forecast checks. This uses unlimited requests; it does not close
  the real policy gate. No bounds, clips, inputs or continuation lengths were
  changed. Logs: `r9-causal-matrix.log`, `r9-policy-and-completed.log` under
  `.orchestration/tasks`.
* Charging transition projection and using real 128-unit policy requests
  exposes the remaining gate. Tall negative k=23 tick 253 starts with a
  136.209 mm terminal support violation. It needs 159 units to solve: two
  outer iterations, 154 sweeps and two trials. At 128 units its current
  prefix passes but its suffix still violates support by 22.878 mm. Inputs,
  previous state and the independent comparison are captured in
  `r9-budget-window.ron`, `r9-budget-inputs.txt` and `r9-policy-diagnosis.log`.
* Cone equilibration needs 152 units; interval rewriting needs 870, or 178
  when its inactive constraints are excluded. A response-preserving terminal
  extension solves the captured window in 68 units, with preparation charged,
  but fails the complete policy fixtures elsewhere. Retained duals reproduce
  the same failure. The one 1.0/1.25/1.5/1.75/1.9/1.98 splitting grid gives
  52/0/0/0/0/0 passing cases out of 60: none is an accepted policy candidate.
  No budget, projection length or assertion was enlarged or suppressed.
* Every experimental runtime analogue lives in test-only scratch source.
  The rejected source bundle and restore script are
  `.orchestration/tasks/r9-experiment-bundle.json` and
  `restore-r9-experiment.py`. Restoring it replaces only the test harness and
  scratch files; it is not an integration candidate. All `r9-*.log` evidence
  remains outside target so sweeping builds does not remove it. The retained
  tests have no dependency on those scratch files.
* Final retained correctness and scoped-check results are recorded in
  `.orchestration/tasks/r9-final-checks.json` and the corresponding logs.
  Model/reference suite: 3 passed, 1 failed (the reserved-precision regression),
  1 ignored, exit 101, 0.98 s. Original runtime regression: 1 failed, exit 101,
  1.51 s, reproducing 82.455447 mm correction and four identical saved
  continuations. The full recorded exact-rig references pass: k23
  sole/correction/absolute 27.938/28.960/112.703 mm; k27
  29.446/29.426/112.703 mm. `make fmt`, scoped Clippy for both harnesses and
  `git diff --check` pass. Runtime code was only reformatted this round.
  Full workspace tests, criterion-7 timings, release binary build and WPO
  verification have not run because the recovery-budget gate remains open.
  No finding is answered fixed. Next work must produce a complete feasible
  causal continuation within the real policy budget before integrating the
  demonstrated precision fix and transition contract.

Round 8 recovery spike (2026-11-14, request cefc0d1370dc75974fccdbbe5ce57225):

* R4-F1 remains open. Stopped under the request's explicit rule, "After three
  experiments in a row that teach you nothing new, stop". The final cold-seed,
  separate-guard and support-guard refinements repeat the same forecast
  infeasibility reaching the present. No admissible complete recovery has
  been established, and no subsequent runtime/image/performance step can
  proceed past that gate. This is not a request to change SPEC or permit
  simulation bone evaluation. The Context and acceptance criteria are intact.
* The unchanged runtime reproduces 0.082455447 m correction at tall negative
  90-degree k=45, with `ground_lod` stuck at 32. The first support violation
  is already tick 245 (0.083304747 m); frozen contacts first disagree with
  their reconstructed current response at tick 253 by 0.062063617 m.
  Final planted-sole error reaches 0.432246411 m. Four saved continuations
  reproduce every subsequent tick, including the freeze.
* New retained files/changes: `games/demo/tests/grounding_recovery.rs` adds
  an active failing regression with the full original 420-tick continuation,
  unchanged 30/30/150 mm assertions, all requested sizes/signs/offsets after
  its initial reported-case check, a 60-tick recovery guard and saved
  continuations. Its ignored historical diagnostic pins the reproduced
  failure. `grounding_diagnostics.rs::audit` reconstructs current response
  and differential history from baked geometry. Full evidence, rejected
  designs and commands are in `docs/grounding-trajectory.md`.
* The important additional defect is missing ankle motion: ball response and
  knee motion do not constrain `foot_l` while foot yaw/tilt changes. A normal
  negative k=30 candidate reported zero residual but moved the ankle
  correction 0.031267195 m at tick 251. Explicit published ankle-response
  history and norm constraints remove this defect in the test-only spike.
  Requested-movement retention, heading forecasts, fresh return progress
  and continued differential checks are necessary too. The capsule forecast
  is accurate to 21 nm in the remaining failing tall window.
* Several causal candidates pass the original k=45 fixture and all 36
  completed turns with saves and planted drift. None passes the expanded
  matrix. The last candidate evaluates 596 of 660 combinations before its
  two failing families stop: tall negative k=27 fails at tick 233, sole
  0.031950959 m and correction maximum 0.031195208 m. Absolute maximum is
  0.130499298 m. Its 36 completed-turn cases pass, with maximum planted
  drift 0.016023989 m and sole error 0.015937459 m. Do not claim all-size
  cancellation acceptance or a feasible complete forecast from those results.
* The failed k=23 window already has a forecast sole-motion violation five
  ticks ahead at cancellation. It moves toward the present on each tick,
  then fails support at tick 228. Current-prefix validity alone therefore
  does not close this finding. A support-derived cold forecast reaches the
  same conflict. Neither these searches nor the internal-guard refinements
  establish mathematical infeasibility. A different approach needs a full
  feasible causal trajectory, including ankle response, before integration.
* Work is also unresolved: norm-preserving knee constraints reduce one
  57,483-unit tangent-plane case to 1,968 units, but the final candidate
  still peaks at 2,079 units versus the 128-unit game budget. R3-F3 remains
  unaddressed in the restored runtime; fixed transition projection must be
  charged when the eventual runtime fix is integrated.
* All experimental runtime/schema changes have been restored. No clip,
  input fixture, golden, snapshot schema, SPEC, version or dependency change
  is retained from this continuation. The rejected test-only candidate and
  its harness are archived in `.orchestration/tasks/r4-recovery-candidate.json`;
  `python .orchestration/tasks/restore-r4-recovery-candidate.py` restores its
  four source files in this checkout for further diagnosis. That candidate
  is not safe to integrate. All 29 `grounding-cancellation-*.log` files and
  restored-check metadata are preserved in `.orchestration/tasks/r4-recovery/`;
  working copies also remain under `target/`.
* Final restored scoped check: one pass (historical trace), one failure
  (active regression), exit 101, 1.71 s. The active test reproduces the
  original 0.082455447 m correction and the historical pins match exactly.
  `make fmt`, scoped Clippy (`cargo clippy -p oxel-demo --test
  grounding_recovery --locked -- -D warnings`, 11.59 s) and `git diff --check`
  pass. No full
  workspace, timing, build, image or WPO verification pass is claimed; no
  finding was answered fixed, commit/push/version bump or reviewer started.

Earlier handoffs describe earlier trees and do not close R4-F1.

Review 3 continuation (2026-11-14, request e19a93355157511bc79851afa1badaf6):

* R3-F1 reproduced exactly on the runtime rig: 0.317866 m correction and
  0.312308 m absolute motion at post-walk turn entry, and 0.211577 m
  correction at idle turn completion. Terrain turns now keep their contact
  and differential response history and use the bounded fallback filter,
  including the transition back to the planner. Initial footprints and
  support clearance come from the previous corrected contacts and physics;
  optional clearance saves with the turn. Foot yaw participates in control
  conversion and response evaluation. The renderer still evaluates all bones.
* The new 400-tick real-rig regression covers all 36 combinations of three
  heights, idle/post-walk requests and both signs of 90/130/180 degrees.
  Every original bound remains: maximum sole error 0.026386 m, correction
  0.028960 m, absolute motion 0.112703 m and planted drift 0.022666 m.
  Serialized continuations match every following tick and each case returns
  to feasible planned grounding. An initial delayed-target blend passed
  motion but slid up to 0.334854 m; it was rejected, with evidence recorded
  in `docs/grounding-trajectory.md`.
* Flat turns retain their direct path and optional clearance is omitted.
  Their footprint regression now calls `probe_animation_ground`, measuring
  the game API rather than only `probe_ground`. The first scoped run passed
  all 18 grounding/LOD tests, unchanged slope/turn goldens and flat dump pin.
  Inspected both slope and all three turn goldens; no image was refreshed.
* The supplementary four-walker guard now measures fresh one-second CPU
  activity and one-minute load. It enforces 2 ms p95 only at <=25% activity
  and load <=25% of logical CPUs; busy/unavailable preflight prints timings
  and skips the assertion. Single-walker and full-island assertions remain.
  README and performance docs describe this coordinator-approved behavior.
* R3-F2: `stress_solver_diagnosis` selects `diagnose(None)` again, while
  `stress_conic_diagnosis` retains the conic solver. Documentation names both.
  R3-F3 remains a non-blocking note: the fixed-size transition projection is
  outside the full planner work counter; this revision does not change that
  accounting or SPEC.
* Final serial focused suites pass all 18 tests. The reference diagnostic
  passes and reports 62 outer iterations / 15872 sweeps at tick 69 and
  65 / 16586 at tick 230. Single-walker timing passes at 1.071582 ms p95.
  Four-walker timing measures 2.001426 ms and correctly skips its assertion
  at load 82.32 / 32 CPUs and 84.8% activity. Full-island timing fails at
  2.376638 ms p95 under that load; no new quiet-machine pass is claimed.
  The failure is retained in `docs/performance.md` and the stage log. After
  workspace tests, load fell to 11.54 and CPU activity to 38.9%; the same
  full-island assertion passed at 1.625591 ms p95, with all selected walkers
  fully planned for 854 ticks and all five exercising slopes. The initial
  failure and later passing rerun have separate logs.
* One uninterrupted `make test` completed with exit 0: 636 passed, zero
  failed and 40 ignored across 70 suites, every workspace target and doctest.
  All nine headless checks pass (250.40 s), including flat pins, fresh-process
  turn replay and save/load. Both island checks pass (223.63 s), including
  fresh-process images/dumps and the unchanged legacy-state pin. Carried
  lights, renderer, viewmodel, crawl and final preview checks also pass.
  Logs and exact stage exit status are under `.orchestration/tasks/turnslope-r3/`.
  Final WPO verification passed `make lint`, `make build`, formatting check
  and scoped Clippy for all nine affected/dependent packages; status is
  `review`. Its rustfmt fixer formatted only the three edited Rust files;
  no functional code changed after the complete test run. No version change,
  commit, push, dependency or reviewer was added.

Round 7 implementation (2026-11-14, request 4c5fd7b9e2d92bc5b3ab3884ee3920bb):

* The structural performance gate passed before LOD: CPU prototype p95
  0.802712 ms, then production 1.076310 ms, with both unchanged all-size
  accuracy scripts passing on the same candidate. The final causal run has
  single-walker p95 0.754623 ms and complete five-character island p95
  1.568891 ms, versus the restored single-walker predecessor 19.812943 ms
  and initial five-character integration 2.820649 ms. A serial twelve-point
  policy sweep justifies one additional planned walker for headroom.
  `docs/performance.md` contains full mean/percentile/max tables and commands.
* `docs/grounding-solver.md` records the unchanged slow ticks, animation
  phases, phase timing, deterministic counts, QP/nonlinear residuals and exit
  reasons. The original five-tick solver input/previous-response fixture is
  retained under `crates/oxel-physics/tests/fixtures`. Its unit regression
  replays the nonlinear solve independently of physics. Timing and capture
  are test-only. The changed solver retains motion balls, detects infeasible
  linearizations, and saves causal preparation; it never reads future input
  or evaluates bones. The requested-motion model diagnostic retains its
  0.046900639 m observed-travel drift versus sub-nanometre requested travel.
* Original and pause/restart slope maxima remain within every unchanged
  assertion: sole 0.026219 m, correction 0.028960 m, absolute 0.116235 m.
  Forecast and current-prefix validity are separate. The final prefix uses
  legal controls and a 28 mm internal support/motion guard, retaining 2 mm
  for baked interpolation while the independent real-rig assertions stay
  30/30/150 mm. Infeasible current output enters bounded preparation or cheap
  correction, and non-finite input never reaches a simulation panic.
* Simulation-owned grounding policy uses squared distance and EntityKey ties,
  range/rank hysteresis, a fair persistent cursor and a work-unit budget.
  Configuration, focus, ranks, remaining work, contact history, prepared
  controls and transition progress serialize. Demo saves include the policy.
  The island retains its existing non-saving Game interface; the common
  policy and full walker state are independently round-tripped in tests.
* Cheap probes and planner output share authored-relative controls through
  32-tick detail changes. Bounded one-tick filtering uses the previously
  validated baked differential metric and authored-axis/neutral-plane data;
  runtime only looks up a scalar motion metric, never samples bones. LOD tests
  cover rank/range crossings, key ties, swing promotion, demotion, exhaustion,
  inactive modes and five saved continuations per size. Every posed bone
  retains the original motion bounds. Actual island swimming measures
  0.025987748 m maximum correction and 269 completely neutral water ticks.
* New heading requests survive an ongoing turn, and chains finish even a
  remainder below 45 degrees. Tests cover both signs of 120/130/170 degrees
  and a queued target requiring further pairs. Initial request threshold,
  planted footprints, cancellation rules and camera-orbit behavior remain.
* Snapshot contacts retain their existing compact shape; preparation and the
  differential state stay in simulation saves. Flat warm-cache release now
  decays the terminal preparation toward a known neutral support plane, so
  the gallery pinned dump and its no-contact flat frames remain unchanged.
  The carried hand/neutral-pose tests pass at every body size.
* Inspected round-7 image refreshes: `ground-slope-045/100.png` for the new
  grounded stance; `tour-359/400.png` over and descending the 20 cm dais,
  including the correctly lowered carried light; `island-0780/1200.png` for
  the new wading/land correction. The final island dump adds current optional
  contacts and simulation preparation. Clearing just the new grounding state
  reproduces the unchanged pre-grounding pin. Island 0000/0240/0420/0540,
  three turn goldens, original orbit framing and every flat tour golden stay
  unchanged. All six island shots and the changed/turn shots were inspected.
* Both gallery fresh processes agree on dumps and images; flat pins and every
  unchanged gallery image pass. Both island fresh processes agree before
  reference comparisons. The CPU island replay passes the legacy-state pin.
  One uninterrupted final `make test` completed with exit 0: 635 passed,
  zero failed and 40 ignored across 70 suites, including every workspace
  target and doctest. All nine headless tests and both island tests pass.
  The first final invocation ended with exit 143 after all nine headless
  tests and the island CPU replay passed, with no assertion failure logged;
  it is not counted as a pass. The successful complete rerun records its PID,
  command, log and exit status under `.orchestration/tasks/round7/` in
  `workspace-test-status.json` and `grounding-make-test-complete.log`.
  Final WPO verification passed `make lint`, `make build`, formatting check
  and scoped Clippy across all nine affected/dependent packages, and set the
  WP to `review`. This configuration omits workspace tests from verification;
  the explicit complete `make test` above supplies that required gate.
* Scoped Clippy passed; core policy 2 tests, animation 18 tests (one helper
  ignored) and physics 70 unit tests pass. Release build passes. Final causal
  evidence is `.orchestration/tasks/round7/grounding-final-causal-gates.log`;
  all rejected experiments and other check logs are retained alongside it.
  The original unbudgeted four-full-planner diagnostic remains failing at
  2.569411 ms p95; the game policy guard passes at 1.645927 ms. R2-F5 remains
  a follow-up. No version bump, commit, push, dependency download or reviewer.

Earlier handoffs below describe historical trees and are superseded above.


Round 6 single-walker gate (2026-11-14, request d8f8cc20f4e7fe1bfd9f080ad2c7a085):

* The owner-required first measurement fails: release mean 5.819025 ms,
  p50 2.848832, p95 17.654845, p99 18.788014 and maximum 20.726960.
  The p95 budget is 2.0 ms. This is the existing 240-tick four-walker
  stress path with only the first walker, using the same collider,
  animation changes, idle/walk start, pause and restart. Movement and
  grounding are timed together; excluded snapshot extraction only makes
  this a lower bound on a complete tick. The source was unchanged when
  measured. The new ignored `single_walker_grounding_cost` test and
  `make -C games/demo grounding-single-budget` reproduce the failure.
* The four-walker test uses the same extracted helper; its count, inputs
  and 2.0 ms assertion are preserved. Mean, p50, p95, p99 and maximum are
  printed for either count. README, Try it and `docs/performance.md`
  document the first gate and mark the remaining round-6 steps unfinished.
* A direct nonlinear projection alternative was swept at 64/256/1024
  forward/backward passes across the full forecast. The first two fail
  unchanged contact or correction assertions; 1024 passes both all-size
  slope scripts but costs 29.832699 ms p95. Saving and shifting that
  feasible forecast with a full original-solver fallback still fails at
  16.769820 ms p95 and 0.031232 m tall-body correction. Both experiments
  restore their source in `finally`; no solver or save-state change is
  retained. Raw logs and restoring scripts have the
  `.orchestration/tasks/grounding-projection-` prefix.
* The original-solver residual grid at 1e-6/1e-4/1e-3 preserves accuracy
  but fails p95 at 20.870116/13.709637/12.970055 ms. At 1e-2 it still
  costs 9.444440 ms and violates the 3 cm contact bound. All are discarded.
  A separate inner-QP grid retaining 80 outer steps also fails: 8/32
  sweeps break accuracy and cost 2.375976/5.205742 ms p95; 128 preserves
  accuracy but costs 14.211370 ms. The original 1e-7 residual and 256
  inner sweeps are restored. Logs use `grounding-residual-*` and
  `grounding-inner-*` under `.orchestration/tasks/`.
* The saved-forecast check retaining all 80 outer and 256 inner steps,
  with a tighter 24 mm internal response guard, passes both all-size
  accuracy scripts but fails at 22.691671 ms p95. This differs from the
  discarded 2/4/8 outer-step warm grid; no work limit was reduced.
  It is restored. An independent slope forecast check reproduces the
  archived double-projection model error: 0.046900639 m drift over 16
  ticks from observed movement versus less than 1 nanometre from requested
  movement. Requested movement with per-tick forecasts and saved full
  solves retains accuracy but costs 12.770388 ms p95; it is restored.
  Keeping that saved initial guess through clip changes also passes
  accuracy but fails timing at 11.287946 ms p95. Every experimental
  solver, cache, forecast and save-state change is discarded. No LOD,
  transition, swimming, turn-chain or image work has started: the owner
  requires the single-walker planner cost to pass first. R2-F1 remains open.
* The final restored-source run passes both unchanged all-size accuracy
  scripts and fails only the timing guard: two passed, one failed, exit
  101, 19.70 s. Sole/correction/absolute maxima are
  0.027096/0.028323/0.113658 m. Final single-walker mean is 6.272845 ms,
  p50 3.240997, p95 19.812943, p99 20.794936 and maximum 21.618918.
  Log: `.orchestration/tasks/grounding-round6-restored.log`. Byte comparison
  confirms runtime source matches the pre-experiment source; formatting,
  scoped grounding Clippy and diff whitespace checks pass. No new full
  workspace, rendering or WPO verification pass is claimed.
* Status is blocked at the owner's explicit first gate: report a failing
  one-walker result rather than proceeding to level of detail. A planner
  cost reduction must precede all remaining round-6 implementation.
  `docs/performance.md` records the tested alternatives and measured
  failures for continuation; no feasibility impossibility or necessary
  SPEC change is claimed. No finding was marked fixed, and no version,
  dependency, commit, push or reviewer was added.

Performance continuation (2026-11-13, request 4de6c9874c147325a029185be258ab9b):

* R2-F1 remains open. The final release island tick is now mean 0.533 ms,
  p50 0.451, p95 1.123, p99 1.882 and max 12.651, against the untouched
  baseline 18.182 / 17.909 / 26.458 / 34.354 / 197.662 ms. The same
  1,200-tick script and RTX 4080 machine were used. The review baseline
  and all raw numbers are in `docs/performance.md`. This meets the single
  island tick budget but does not establish headroom for several walkers.
* Added an ignored manual four-walker timing regression on the actual
  20-degree slope, including idle, walking, pause and restart. Its final
  mean is 21.432 ms, p50 11.135, p95 64.747 and max 72.278. The 2 ms
  p95 assertion fails. `make -C games/demo grounding-budget` reproduces it;
  `grounding-profile` builds release and profiles the island. Both targets
  and their README entries are retained.
* Retained analytic constraint Jacobians, independently checked against
  central differences, fixed-size local/edge evaluations, cached baked
  geometry, sparse dual coordinate QP updates, and four coarse capsule
  queries over the same 16-tick forecast. Geometry and support still sample
  all 17 ticks. Signed local inequalities preserve the exact absolute bounds
  at zero-width swing limits. The original dense QP is test-only reference
  code; its production singular-matrix panic is gone. No new dependency,
  snapshot field, persistent planner state or runtime bone evaluation remains.
* The original and pause/restart runtime slope tests pass all body sizes,
  with every original assertion enabled. Final combined maxima are sole
  0.027096 m, correction 0.028323 m/tick and absolute motion 0.113658 m/tick.
  The release command selecting those tests plus the ignored timing guard
  reports two passed, one failed in 19.04 s; the failure is timing only.
  The three planner unit tests and pinned flat gallery dump check pass.
* Rejected the cold iteration-cap grid (2/4/8/16) and the twelve-point saved
  forecast grid (2/4/8 steps, 0.9/1.0 decay, 24/26 mm internal motion limit).
  They fail accuracy or stress timing. Terminal repair and a current-tick
  projection cannot rescue missed swing preparation. All cache/save changes
  and those paths were removed. The discarded source is backed up under
  `.orchestration/tasks/grounding-discarded-warm.rs`.
* An active-set QP improved some cases but did not meet the stress budget.
  The last three numerical experiments (interior linearized targets,
  unrestricted backtracking and conservative signed angular faces) retain
  accuracy but give four-walker p95 49.908 / 42.713 / 51.438 ms. All were
  discarded. This session stops under its explicit rule: "After three
  experiments in a row that teach you nothing new, stop". No further solver
  experiments are authorized in this continuation. Re-evaluation should
  choose a different constrained-solver approach that preserves preparation
  and the unchanged motion bounds; no impossibility or necessary SPEC change
  is claimed. The expensive slope path repeatedly needs many cold nonlinear
  iterations; simply reducing them is invalid.
* `make fmt lint build` passes, including workspace Clippy. No complete
  `make test` or WPO verification is claimed for this continuation. No images
  or golden dumps were regenerated: the solver budget remains unresolved,
  and affected nonflat evidence still needs a fixed-build replay/image check
  after the final solver change. Existing previous-round image/test claims
  below describe that earlier tree, not this optimization.
* Final logs: `.orchestration/tasks/grounding-perf-restored.log`,
  `grounding-perf-final-profile.log`, `grounding-perf-final-checks.log`,
  `grounding-perf-final-flat.log`; rejected grids are `grounding-iteration-*`
  and `grounding-warm-*` logs in the same directory. No finding was marked
  fixed, and no commit, version bump, push or reviewer was started.

Current slope integration (2026-11-13, request 0271f1614c41bab001483616020ac157):

* R1-F1 is answered on the owner-approved slope scope. The original runtime
  correction regression passes at all three sizes, with every original sole,
  absolute-motion and correction assertion retained. The full original slope
  fixture is unchanged. An additional pause/restart fixture and serialized
  contact continuation also pass. Stairs retain their original measurements
  in ignored tests naming WP-0082; no stair goldens remain in this change.
* The build script now measures thigh length and signed flex beside the
  existing reach/sole markers. The simulation plans changes in reach angles
  and signed flex, with a 16-tick forecast of current travel, known clip clocks
  and physics. It never samples or solves bones or reads future input.
  `GroundPose.shape` retains six angles and ten scalar response values
  (128 bytes); horizon arrays are transient. Flat contacts omit this field.
* The renderer adds these changes to its actual sampled flex and direction,
  preserving crossfade continuity near straight reach. It still owns bone
  evaluation, two-bone IK, foot tilt and pelvis application. Procedural turn
  targets keep their existing footprints and yaw. The new scaled renderer
  test preserves the neutral pose exactly and checks the carried hand moves
  by exactly the same pelvis offset; the simulation carries no sagittal offset.
* Runtime original slope sole/correction/absolute maxima are respectively
  0.027087/0.027609/0.113425 m. With the additional pause and restart they are
  0.027091/0.027624/0.113425 m. Full per-size results, rejected short forecasts
  and the split rationale are in `docs/grounding-trajectory.md`.
* The compact-history prototype passes all three slopes in 120.26 s. The
  no-forecast variant fails at tick 74; a single horizon 2/4/8 grid fails the
  all-size gate. Neither failure changed a bound. The runtime original and
  pause/restart checks pass independently in 23.45 s and 19.40 s.
* Scoped Clippy passes. The grounding suite initially reported 13 passed,
  one failed (only the two slope image comparisons), 19 ignored. Inspected
  and refreshed `ground-slope-045/100.png` for the new smoother stance.
  Turn goldens and footprint/interruption/save tests pass. The fresh-process
  gallery tour passes in 69.38 s, retaining pinned dumps and all existing
  gallery goldens; `tour-539` remains the original camera-orbit front view.
* The final slope-image recheck passes in 10.76 s. The explicit turn script
  produces identical dumps and screenshots in separate processes (26.69 s).
  Re-inspected all three unchanged `ground-turn-015/045/060.png` captures.
  The island run completes in 173.22 s, proving fresh-process dump and image
  equality before the old-golden comparisons. Inspected and refreshed only
  `island-0240/0420/0780/1200.png` for the new grounded stance and pelvis
  height; start and swimming images stay unchanged. Its final dump changes
  only the optional ground record, retaining the original simulation state.
* Existing gallery images changed by this WP remain only `tour-359.png`
  (standing over the dais edge) and `tour-400.png` (descending it), inspected
  in the earlier round and passing the final fixed-build tour. Flat gait
  images, original orbit framing and pinned dumps are unchanged.
* One uninterrupted `make test` completed with exit 0: all workspace targets
  and doctests pass. Full log:
  `.orchestration/tasks/grounding-slope-make-test.log`. Grounding passes 14
  tests with 19 ignored (370.43 s), headless passes all nine tests (205.50 s),
  and island passes both tests (615.52 s), including its original-state pin.
  The final preview suite also completes in this invocation. Final WPO
  verification passes `make lint`, `make build`, the formatting check and
  scoped workspace Clippy, and sets status to `review`. Its only fixer change
  formats the new renderer test; no functional code changed after the full run.
* An initial island command ended with exit 143 after reaching its old golden
  dump mismatch; that invocation is not claimed as a pass. Its subsequent
  complete run established determinism, the inspected goldens were updated,
  and the uninterrupted workspace run above now passes every target.
  No commit, push, version bump or reviewer was started; WPO owns integration.


Round 5 continuation handoff (2026-11-12, request 0d2e741359db24dc25cfec1445c733be):

* The CPU feasibility step now passes all six original recordings, with all
  assertions enabled. Discrete stance choices plus hard constrained solving
  resolve the previous normal/tall failures. Exact renderer/physics validation,
  swing fade, reach and neutral boundaries remain checked. See
  `docs/grounding-trajectory.md` for measurements and the complete commands.
* The successful original-renderer run took 277.21 s. Tall stair sole error
  is 0.029499588 m, absolute motion 0.117757523 m, correction 0.029499624 m.
  Right stances 156–184 and 247–328 use one higher tread (0.125 and 1.0 m).
  The normal stairs measure 0.029622195 m sole error and 0.029833000 m
  correction. Every rejected discrete assignment prints its first violation.
* The numerical cause of the old optimizer stall was a Cartesian target
  height square root at folded swing configurations. Spherical end-effector
  coordinates preserve every old pose within one micrometre and avoid that
  boundary. Central differences and an infeasible-start primal-dual QP enforce
  support, landing, reach and motion inequalities together. Nominal/coupled and
  inconsistent-QP unit tests pass; scoped Clippy passes.
* A test-only target-before-IK blending variant also passes all six recordings
  (101.28 s). It is being examined for a causal planner whose constraints use
  baked endpoints and reach, with all bone sampling and IK still in the renderer.
  A one-tick endpoint/reach controller, its landing-policy grid and a directly
  baked compression variant all failed the real posed-bone checks. All these
  causal experiments and their API additions were archived and reverted;
  see the rejected-causal-prototypes section of `docs/grounding-trajectory.md`.
  No runtime code, schema, clips, fixtures or images changed in this round.
  R1-F1 remains open until the runtime path passes.
* Final scoped verification: Clippy passes; the release trajectory test filter
  passes three tests with four development spikes ignored (8.89 s), including
  all-size exact baseline equivalence and nominal/inconsistent constrained-QP
  tests. The retained source contains only the validated offline solver and
  evaluator extensions; failed causal code is in ignored scratch backups.
* Next: establish a causal predictive contact trajectory using only current
  animation state, baked geometry and physics, with explicit preparation and
  landing deadlines. The demonstrated stair paths include a bounded pelvis
  translation toward the rear foot (up to one quarter of leg length); the
  current runtime snapshot has no such field. If implementing it, carry the
  same offset to the held light. A one-tick geometric-response estimator did
  not bound actual knee correction, even after the bake experiment. Do not
  repeat that controller grid or the older easing/reserve/softness grids.
  The original and target-blending CPU certificates are reference paths, not
  permission to sample bones or read future inputs in simulation.
* After runtime success, keep every assertion enabled across both terrains and
  all sizes, then recheck turning, flat pins, replay and carried lights, refresh
  only affected images, inspect them, complete one full `make test`, and run
  WPO verification. Status remains in progress for continuation; this is not
  an external block or a spec-change request. No finding is marked fixed.
* Logs: `.orchestration/tasks/trajectory-round5-spherical.log`,
  `trajectory-round5-target-final.log`, `trajectory-round5-equivalence.log`,
  `trajectory-round5-unit.log`, `trajectory-round5-clippy-final.log`. All six
  baseline-equivalence cases pass. The original restored runtime still reports
  the recorded 0.162843 m correction; no full workspace test, build or WPO
  verify is claimed for this checkpoint.

Round 4 trajectory spike (2026-11-12, request d007c48988b513eb1dfadec6a7088309):

* R1-F1 remains open. Added a CPU-only recorder, analytic search evaluator and
  whole-sequence constrained trajectory search in
  `games/demo/tests/grounding/trajectory.rs`. The original `measure`, all
  acceptance assertions, clips, scripts, fixtures and measurement coverage
  remain unchanged. No runtime, snapshot schema, build table, SPEC, README,
  golden or pinned dump was changed in this round.
* The recorder captures the entire existing slope and stair sequences,
  including walk start, swing, landing, pause, restart and flat release.
  Before searching, it compares every captured bone with the actual runtime
  pose within one micrometre, at every tick and all three sizes. The search
  evaluator is independently checked against the actual renderer solver.
  Clip-bounded weights demonstrate swing fade; neutral boundaries compose
  the original pose exactly. Final support rays use the renderer's actual
  posed soles, not the requested target or a remembered support plane.
* The final candidate includes a test-only sagittal pelvis offset capped at
  one quarter of the shorter leg's length. This is not a runtime integration
  or an authorization to compute bones in simulation. All test-only pose
  evaluation and future recording access stay in this module.
* The combined release command in Try it completed: **one passed, one failed**,
  exit 101, 38.26 s. Baseline equivalence passed every size. The spike found
  candidate paths within all measured limits on all slopes and the 1.4 m
  stairs. It did not find a complete admissible trajectory. Log:
  `.orchestration/tasks/trajectory-round4-final.log`; every-tick target CSVs:
  `.orchestration/tasks/trajectory-r4-{stairs}-{height-cm}.csv`.
* After all three search/refinement attempts, 1.8 m stairs measure sole error
  **0.030197158 m**, correction **0.030063878 m/tick**, absolute motion
  **0.090599978 m/tick**. First violation: tick 391, `foot_r`, correction;
  largest correction: tick 395, `ball_r`. All three attempts have identical
  final measurements. The 2.1 m case still measures **0.059688312 m** sole
  error and **0.045205453 m/tick** correction, first violating correction at
  tick 178, `calf_l`; its largest correction is at 322, `calf_l`.
  No threshold was relaxed or failure hidden.
* `docs/grounding-trajectory.md` records each rejected design's first failed
  constraint/tick, the original measurements and the complete final table.
  The measured conflict combines rear-leg reach near full extension,
  preparation for a higher landing and the per-tick correction bound.
  A micrometre-scale crossing of a riser can lose a whole tread; region
  polishing removes that artifact but does not satisfy the remaining bounds.
  The simple necessary support-height check finds no immediate contradiction.
  These failed searches do **not** prove infeasibility or justify a SPEC change.
* Re-ran the unchanged runtime regression in release mode: exit 101, one
  failed, ten filtered out, 7.29 s. It reproduces the original **0.162842885 m**
  correction at tall-body stair tick 345, `calf_r`, while every original sole
  and absolute-motion check passes. Log:
  `.orchestration/tasks/grounding-round4-runtime.log`.
* `make fmt`, scoped Clippy (`cargo clippy -p oxel-demo --test grounding
  --locked -- -D warnings`) and `git diff --check` pass. One long debug spike
  was intentionally stopped by its PID with SIGTERM to switch to release;
  the full release run above completed. An indexing-error prototype was
  discarded; startup unsupported weights and the full flex domain were fixed
  before final all-size baseline validation.
* Stopped under the session brief's instruction: "After three experiments in
  a row that teach you nothing new, stop". The final normal-body refinements
  reproduce the identical remaining failure, and no subsequent runtime or
  image step can proceed before the required feasibility gate. Status is
  blocked for coordinator selection of a different constrained trajectory
  approach. Recommend a reliable solve with hard actual-support/landing
  constraints and discrete tread choice, using the validated CPU evaluator;
  not another easing/reserve/softness grid. No approval to change SPEC 5.15
  or move bone evaluation into simulation is requested or assumed.
* No full workspace test, release binary build or WPO verification is claimed
  for this round. The existing correction regression fails. No finding was
  marked fixed, and no dependency, version, commit or push was added.

Round 3 continuation (2026-11-12, request bbf306863836ceed12dbadfb73b98a8e):

* R1-F1 remains open. All runtime, snapshot-schema and build-table experiments
  from this session were discarded. The only retained implementation-side
  change adds failure diagnostics to `measure`: the world-space posed and
  authored motion and both contact records at the worst correction tick.
  All original assertions, animation inputs and terrain fixtures are unchanged.
* The restored-runtime regression fails with exit 101, one failed and eight
  filtered out, in 9.53 s of test execution. Maximum correction remains
  0.162843 m at tall-body stair tick 345, `calf_r`. Every measured original
  sole and absolute-motion bound passes. Log:
  `.orchestration/tasks/grounding-round3-final.log`.
* At that worst tick the posed world delta is
  `(0.023634, 0.124540, 0.049431)` m while the authored world delta is
  `(0.000000, -0.018231, -0.025240)` m. The right weight changes
  0.426650 to 0.662113 and lowering changes 0.447825 to 0.445584 body
  metres. The recorded previous/current contacts allow inspection of the
  complete inputs without reconstructing another scratch executable.
* Discarded structural experiments, separate from the earlier tuning grids:
  (1) per-foot transverse reach-compression intervals with free-foot height
  compensation failed on the small slope at 0.052146 m sole error and
  0.187108 m correction motion; (2) stance anchors extended to slopes moved
  the singularity into release, reaching 0.131091 m correction motion on
  the normal slope; (3) full end-effector solving with authored flex and
  a minimum flex reserve passed the original sole/motion bounds at all sizes
  but still reached 0.128515 m correction motion. A 12-tick future reach
  probe did not resolve it: the maximum remained 0.123450 m. These do not
  justify relaxing swing correction or moving bone evaluation into simulation.
* A marker-space trust-region projection of foot targets was also discarded.
  Projecting along a support plane can move the point onto a different stair
  tread; keeping the old plane then loses actual support. Its worst correction
  was 0.525765 m and it violated contact and absolute-motion bounds. Do not
  reuse it without validating the resulting point against actual support.
* A second structural design used two pelvis degrees of freedom (lowering
  and bounded sagittal translation) to preserve both legs' authored reach
  compression, calculated from marker distances only. Explicit reach penalties
  were necessary: a clamped compression scalar otherwise mistakes an
  unreachable target for an admissible straight leg. This design still failed
  the contact and correction bounds. It was not integrated with carried-light
  offsets and is not a candidate implementation.
* Combining that design with a single horizontal target blend, bounded target
  release, and build-time next-landing markers improved individual correction
  measurements but did not satisfy the criteria together. The final variant
  measured slope correction 0.032411/0.039394/0.048012 m for small/normal/tall
  bodies with zero sole error; stairs measured
  0.050634/0.058374/0.065006 m correction and
  0.110000/0.360000/0.360000 m sole error. Slower world-height tracking leaves
  the foot below a new tread at landing. Three landing-planner variants failed
  to resolve this tradeoff; no further variants were retained or run.
* Logs have the prefix `.orchestration/tasks/grounding-` and suffix
  `-round3.log`. The final discarded source is backed up under
  `.orchestration/tasks/round3-discarded-*`; the restoration script is
  `.orchestration/tasks/restore-grounding-round3.py`. Those files are scratch
  evidence, not changes to integrate. No image or pinned dump was changed.
* Stopped under the request's repeated-experiment stop rule. Status is blocked
  for coordinator re-evaluation of the trajectory design, not a claim that the
  required simulation/renderer split is impossible. A next design needs an
  explicit landing deadline and actual-support constraint together with the
  near-extension reach trajectory; another constant easing/reserve sweep is
  not supported by the measurements. No permission to compute bones in
  simulation is assumed or requested here.
* Formatting check, `cargo clippy -p oxel-demo --test grounding --locked --
  -D warnings`, and `git diff --check` passed. `cargo test -p oxel-anim`
  passed: 16 tests, one ignored subprocess helper, and zero doctests. No full
  workspace test or WPO verify was run with the known failing regression.
  No finding was marked fixed, and there was no commit, push, dependency
  addition or version change.

Continuation (2026-11-12, request 66ceb069770f5182ba58dcd669ba35a3):

* R1-F1 is still open. All runtime experiments from this session were
  discarded, and the original 3 cm correction, 3 cm sole and 15 cm motion
  assertions remain intact. No goldens changed and no finding was marked
  fixed. The only retained code change documents the bounded float-to-index
  conversions with the house-rule Clippy expectations (R1-F4).
* Tested soft full-extension IK with ankle targets blended before solving,
  including swing compensation for pelvis lowering. Swept softness
  2/4/8/16 cm against extra pelvis reserve 0/3/8/15 cm, across both terrains
  and all three body sizes. No combination met all three original bounds.
  The sweep temporarily disabled assertions solely to collect all metrics;
  its `finally` restored the test. Script:
  `.orchestration/tasks/soft-ik-sweep.py`. Its exit zero records a completed
  measurement grid, not a passing acceptance test.
* At softness 2 cm and reserve 3 cm, slope sole errors were
  0.029748/0.036939/0.042332 m and correction jumps
  0.043002/0.055658/0.065152 m for small/normal/tall bodies. Stair errors
  were 0.050270/0.071321/0.064920 m and correction jumps
  0.070650/0.107430/0.124019 m. The tall body's motion was 0.162359 m.
  Increasing softness to 16 cm and reserve to 15 cm still left stair
  correction jumps 0.108325/0.151844/0.183991 m, with sole errors
  0.062092/0.071321/0.081897 m. Do not repeat this grid.
* A separate unweighted-reach preparation probe (remove the stance-weight
  multiplier from `required_reach`, with 4 cm soft IK and blended targets)
  failed immediately on the small-body slope: sole error 0.033262 m,
  correction jump 0.043441 m, exit 101. It too was discarded.
* Design question for the orchestrator/user: approve moving persistent leg
  correction state and its bounded update into the simulation, permitting
  it to evaluate leg poses, with the snapshot carrying the resulting compact
  corrections? Recommend this over further contact-easing parameter sweeps.
  The renderer would still consume snapshots deterministically and flat
  snapshots would still omit correction. This changes SPEC 5.15's explicit
  rule that the simulation never computes bones, and likely requires an
  animation dependency in the simulation integration. No such architectural
  change is implemented or authorized here. Status is blocked for that
  decision, not a claim that every possible existing-split solution has
  been disproved. The supplied repeated-experiment stop rule also calls for
  stopping unsuccessful tuning rather than repeating these grids.
* Final restored-runtime check: `cargo test -p oxel-demo --test grounding
  terrain_correction_does_not_pop -- --nocapture` failed, exit 101, with
  the original 0.162843 m correction jump at stair tick 345, `calf_r`.
  `cargo clippy -p oxel-core --all-targets --locked -- -D warnings` passed,
  as did `git diff --check`. No full workspace test or WPO verify was run
  while R1-F1 remains unresolved.

Continuation diagnostics (2026-11-12, request f5a6cc793fda1f05cda66a4703b857ef):

* R1-F1 remains open. No experimental runtime changes retained. The existing
  failing test now reports the tick and bone of its maximum correction for
  each terrain and body size. Final focused reproduction exits 101: slope
  maxima are 0.066979/0.086116/0.100469 m at tick 61, `calf_r`; stair maxima
  are 0.092015 m at tick 347, `ball_r`, and 0.107189/0.162843 m at tick 345,
  `calf_r`. The contact and absolute-motion bounds still pass in that run.
* Direct position diagnostics identify the slope singularity: at scale 1,
  tick 60 has hip `(0.10105, 0.80282, 0.08881)` and ankle
  `(0.17576, 0.00351, 0.08979)`, almost straight. At tick 61 the hip drops
  to y=0.79033 and ankle rises to y=0.01065; the grounded knee z changes
  from 0.08926 to -0.01456 while its authored z changes from 0.05658 to
  0.03862. Supported weight is already 1 at both ticks. Weight easing alone
  therefore cannot fix this transition.
* Additional discarded experiments, separate from the earlier 18-point grid:
  (1) full supported weight during swing leaves that slope jump unchanged
  and increases tall-body absolute motion to 0.165142 m;
  (2) blend ankle targets before solving, reserve 8 cm of leg compression in
  simulation reach, and solve even at zero weight: slope correction falls
  to 0.054614 m at scale 1, but sole error reaches 0.030320 m;
  (3) with the same compression reserve, solve full terrain targets throughout
  swing: all original contact and absolute-motion bounds pass at all sizes,
  but correction maxima remain 0.043053/0.055353/0.064579 m on the slope and
  0.066424/0.123450/0.109602 m on stairs. This also fails to fade swing
  correction, so it is not a candidate final implementation.
* Final command: `cargo test -p oxel-demo --test grounding
  terrain_correction_does_not_pop -- --nocapture`, one failed, eight filtered
  out, 14.78 s. No goldens changed, no full test or verify run, no finding
  marked fixed. Runtime implementation remains the preceding handoff tree.

Round 2 remains incomplete: R1-F1 is open. The correction-only regression
`terrain_correction_does_not_pop` fails at 0.162843 m/tick against its 0.03 m
bound. Do not treat the earlier verification as approval of this tree.

Round 2 changes and continuation:

* Added a separate correction-motion measurement: subtract each tick's clip
  bone positions from its grounded positions, scale to world metres, then
  compare those corrections across ticks. It exercises both terrains at all
  three body sizes and reproduces the review, while the original sole and
  absolute-motion checks remain unchanged. The grounding suite reports eight
  passing tests and this one failure. Log:
  `.orchestration/tasks/grounding-round2.log`.
* Tested target blending in place of solved-rotation blending, supported
  weight easing, swing compensation for pelvis lowering, and a preload.
  An 18-point sweep covered preload 3/10/20 cm, weight change 0.04/0.1/1 per
  tick, and pelvis easing 0.005/0.015 m per tick at every size. No point met
  both sole and correction bounds. The slower weights delayed foot landing;
  lowering and target changes near straight-leg reach still moved knees too
  rapidly. A separate reach calculation preserving authored flex also missed
  the sole bound. All these experiments were discarded. Sweep script and
  measurements remain in `.orchestration/tasks/sweep-pop.py` and
  `.orchestration/tasks/sweep-pop.log`; do not repeat this tuning grid.
* Implemented the coordinator decision on R1-F2: `Walker::request_turn`
  accepts a gameplay heading. Camera look no longer starts or redirects
  turns, including chained half turns. `TurnState.target` saves the requested
  heading. The demo's script-only `Turn` action explicitly requests the look
  heading in `turning.input.ron`. Existing turn, interruption, save/load and
  turn golden tests pass. A physics regression proves that 300 orbit ticks
  leave the body heading alone, and that an explicitly requested half turn
  completes despite subsequent camera orbit. SPEC 5.15 matches this rule.
* Restored the original `tour-539.png`, inspecting its front view beside the
  rendered actual. The tour recheck required no change to `tour-359.png`.
  The final fixed-build `tour_matches_goldens` passes (108.57 s), proving
  fresh-process dump and screenshot equality, unchanged dump pins, and all
  gallery goldens including the restored 539 and unchanged 359. Log:
  `.orchestration/tasks/grounding-orbit-tour-final.log`.
* Fixed the `TurnState` doc comment (R1-F3). R1-F4 remains optional and
  unchanged. Removed `target/popcheck` with approved request WP-0057-A1.
* `make fmt`, all oxel-physics tests (65 unit, 11 integration passed; one
  measurement ignored), and oxel-anim (16 passed; one subprocess helper
  ignored) pass. Scoped Clippy for core, anim, physics and demo with
  `--all-targets --locked -- -D warnings` passes. No full `make test` was run: the coordinator assigned that
  to the integration gate. No new verification claim is made while R1-F1 is
  unresolved. No commit, version bump, or push.

Earlier implementation details and verification, superseded where the round
2 notes above differ:

* The simulation interpolates build-time sole and leg-reach geometry tables,
  probes physics, and owns eased terrain targets, weights, normals, pelvis
  lowering and turn headings. Optional `Skinned.ground` is the only renderer
  input; no posed bone feeds the simulation. Tables avoid runtime bone
  sampling and a simulation dependency on the animation crate. First-person
  bodies and viewmodel arms omit the correction.
* Stair stance anchors stay on their tread and release through the full
  swing-height range. Slopes use the authored horizontal arc. World-space
  target and pelvis easing counters capsule rises. Eight flat ticks start an
  eight-tick anchor release; required reach remains active until the release
  completes. The controller skin permits 5 mm clearance variation, including
  scaled instances. Flat snapshots omit contacts once settled.
* The lowering limit is 60 cm in body metres. A sweep of 40/45/50/60 cm with
  the standing pause and restart at all three sizes found only 60 cm met both
  unchanged bounds. Smaller caps saturate on an extended rear leg after the
  restart. The inspected `ground-stairs-328.png` shows that extension. The
  renderer applies only the eased simulation lowering, with no extra reach
  correction. Carried lights subtract the same displacement; a hand-bone
  regression checks that leg IK moves it by precisely this offset.
* Slope maxima at 1.4/1.8/2.1 m: sole error 0.020169/0.025576/0.029631 m;
  bone motion 0.099354/0.127741/0.149031 m per tick. Stair maxima with the
  standing pause: error 0.025798/0.027184/0.026200 m; motion
  0.094873/0.136367/0.142382 m per tick. Bounds remain 3 cm and 15 cm.
  Instance-scaled fixtures scale movement with the authored stride; they do
  not pretend a scaled clip retains its original world speed.
* Procedural quarter turns were simpler than another authored clip family.
  Larger turns chain pairs; both signs of 90 and 180 degrees are measured.
  Planted ankle and ball drift print 0.000000 m; foot yaw stays fixed too.
  Movement interruption at ticks 15/45/75 measures 0.158368/0.147430/0.174055 m
  maximum bone motion. Its separate 20 cm bound includes the gait arc and
  the existing 0.1 rad body-heading step; terrain traversal retains 15 cm.
  Save/load mid-turn continues with identical dumps at every remaining tick.
* New inspected goldens: `ground-slope-045/100.png`,
  `ground-stairs-215/285/328.png`, `ground-turn-015/045/060.png`.
  Existing gallery goldens now change only for `tour-359.png` (standing across
  the 20 cm dais) and `tour-400.png` (descending it). The original front-view
  `tour-539.png` is restored after removing camera-driven idle turns.
  Ordinary flat gait frames 580/600/604/640 match their original
  goldens. Both pinned and golden tour dumps remain unchanged.
* The existing island beach-to-sea-and-back script supplies real island
  slope evidence. Its fresh-process dumps and screenshots agree. Updated and
  inspected `island-0240.png`, `island-0420.png`, `island-0780.png` and
  `island-1200.png` for the nonflat grounded pose. `island-1200.ron` adds only
  optional contact data. Its original unmodified dump is now pinned as
  `pinned/island-1200-before-grounding.ron`; clearing just the new contact
  field in the replay reproduces that pin byte for byte. Start and swimming
  goldens remain unchanged.
* Exact hand displacement now applies the full inverse parent transform,
  including the imported root scale. World-height pelvis easing is explicitly
  clamped after easing; rise-at-maximum and descent-at-zero regressions cover
  the stored value used by carried lights.
* Final workspace runs proved fresh-process dump and screenshot equality for
  the gallery, island and turning scripts, including final yaw and lowering
  fixes. All eight grounding tests passed. Workspace all-targets tests passed
  through every preceding target, but `make test` was terminated with exit
  143 during the last `previews_match_goldens` test, with no assertion failure.
  That test passed separately (142.49 s); `cargo test --workspace --doc` also
  passed. Thus every test target and doctest completed across split runs;
  the interrupted `make test` invocation is not claimed as a pass. Logs are
  under `.orchestration/tasks/grounding-workspace-tests-final.log` and
  `.orchestration/tasks/grounding-doc-tests.log`. WPO round verification runs
  lint, formatting, workspace clippy and release build, and omits the configured
  workspace test stage; the explicit test evidence above covers it.
* No version bump, commit or push was made; WPO owns integration.
