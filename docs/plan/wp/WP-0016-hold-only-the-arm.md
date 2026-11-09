---
id: WP-0016
title: Hold the lamp with the arm, not the whole torso
milestone: M2
lane: m2
status: done
depends_on: [WP-0015]
builder: code-hard
reviewer: review
owns: [crates/oxel-render/**, crates/oxel-core/src/snapshot.rs, crates/oxel-core/src/lib.rs, games/demo/**, docs/demo.png, SPEC.md]
delegate: none
mode: single
skills: []
---

## Goal
In third person a body carrying the lamp walks, runs and sprints with its whole gait (hip bob, torso sway, the left arm's swing); only the right arm holds still, and the lamp model stays in her hand.

## Context
- WP-0013 (done; read its Handoff and Review 2) added the hold pose: `hold_pose` in `crates/oxel-render/src/renderer.rs` overrides the right arm and fingers and puts every ancestor of the held arm at rest (`clavicle_r`, the spine bones, `pelvis`, the root), so the hand stays at a fixed place in the body's frame and `Carry::body` (`crates/oxel-core/src/snapshot.rs`) can place the light there from the simulation. The demo draws the world body with `HOLD`, so in third person her pelvis and torso stay frozen at rest while her legs walk or run (WP-0013 R2-F1). Keep that rest-the-ancestors behaviour for the viewmodel arms: in first person they hang from the camera and must not bob.
- For the world body, hold only from the shoulder down (`upperarm_r` and below; decide whether `clavicle_r` holds too and say why), and let the ancestors play the clip. The hand then moves with her torso by a few centimetres, so a lamp at a fixed offset would drift off it.
- Draw the lamp model at the hand instead: a generic renderer feature, an instance attached to a bone of a skinned instance in the same snapshot (posed by that body's palette, at a fixed offset in the bone's frame), so held items follow the hand they are in. Design the snapshot field so a game can attach any model to any named bone; make the lamp the first user. The simulation still owns the light: it stays at `Carry::third_person`, the held hand's position at rest. Measure the distance between the light and the drawn lamp over a walk, run and sprint cycle and put the maximum in the Handoff; it must be under 6 cm (the light grid's 1/16 m, SPEC 7.5), or the rest offset gets tuned until it is.
- Third-person tour goldens and `docs/demo.png` (tour frame 539, 3x) change: look at each. First-person goldens must not change. The crawl gate (`make crawl-tour`, SPEC 8.6) must still hold.
- Update SPEC 7.7 and 5.15 for the world body's hold and the attached instance (the user approved this change).
- **Re-evaluation note (2026-11-08).** Round 1's measurements show the drift is not "a few centimetres": each gait's clip carries a constant forward lean on `spine_01` (walk 2, run 8, sprint 15 degrees) and a pelvis drop of 3 to 8 cm, so no single rest offset fits all three gaits (best 15.5 cm). The cause is the WP's one fixed `Carry::body`, not the hold design. Resolve it as follows, not with the builder's options A to C: A rests the lean and holds the arm in the body frame, which breaks criterion 1 ("`hand_r`'s rotation relative to `upperarm_r`'s parent chain stays the hold pose"). B rests the spine and loses the Goal's torso sway. C relaxes criterion 3, and that may not happen.
  - **Light offset per gait (replaces "it stays at `Carry::third_person`, the held hand's position at rest").** The simulation still places the light and still never samples bones. It picks the clip for each gait (`gait_anim`, `AnimState` in `games/demo/src/lib.rs`), so it can also pick a body-frame offset for each gait: `Carry` holds one offset per gait (idle, walk, run, sprint). Each is the centre that minimises the maximum distance to the posed lamp over that gait's cycle, measured once from the renderer's posed palette and written as constants with a comment saying how they were measured. During a gait crossfade the light moves between the two offsets with the same fade weight the `AnimState` uses, so it never jumps. `Carry::third_person` takes the gait, or the anim state. This stays inside the SPEC 7.7 change the user approved ("the held hand's point in the body's frame", now one per gait). It remains deterministic and stays in the dump.
  - **Hold.** Keep round 1's split: `HOLD` holds the arm in its parent frame from `upperarm_r` down, `clavicle_r` at rest; `HOLD|STEADY` is for the viewmodel and the first-person body. Try every ancestor playing first. Only if a per-gait centre still leaves some gait over 6 cm, rest `spine_01` alone for `HOLD` world bodies (the pelvis, `spine_02` and `spine_03` keep playing, so criterion 1 and the Goal's hip bob and sway still hold), then re-measure. Report both configurations' per-gait maxima in the Handoff, with the one you chose.
  - **Criterion 3 measurement.** Measure over every tick of one full cycle of idle, walk, run and sprint, plus one crossfade between each pair of neighbouring gaits. Use the posed lamp position (the attached instance's origin, the light's anchor), not the hand bone. Put each gait's maximum and the overall maximum in the Handoff, and make it a test (in `games/demo` or `oxel-render`) that fails above 6 cm.
  - If both configurations leave a gait over 6 cm, set `status: blocked` with the per-gait numbers. Don't pick a different design yourself.
- **Re-evaluation note (2026-11-08), after round 2.** This replaces the single per-gait centre above. The spike's numbers settle it: a centre per gait handles the lean and the drop, but the pelvis and `spine_03` yaw swing the hand she holds in front of her sideways (walk ±4.1, run ±6.1, sprint ±7.1 cm), so no fixed point gets run (6.30) or sprint (7.34) under 6 cm. Resting `spine_01` changes nothing, so drop that fallback. The builder's options, ruled on:
  - (1) Accept 6.3 and 7.3 cm: that weakens criterion 3. Rejected.
  - (2) Rest the yaw: that loses part of the Goal's "whole gait". Rejected.
  - (3) Have the light follow the clip's phase: this meets the Goal and every criterion. **Do this.**

  It is the same principle as the per-gait offset, sampled more finely. The simulation still owns the light, still never reads render state or computes bones (SPEC 4 `skinned`: "without the simulation computing bones"), and stays deterministic and in the dump.
  - **Offset table per gait.** Each gait has a table of body-frame light offsets, one per tick of its clip's cycle (walk 48, run 40, sprint 34). Idle may keep a single centre, since it is 1.11 cm. You may store fewer keys and interpolate linearly by phase, as long as the test below passes. Measure the table once from the renderer's posed lamp: the attached instance's origin on `hand_r` at `Carry::in_hand`, with `HOLD` world-body posing (arm held in its parent frame from `upperarm_r`, `clavicle_r` at rest, every ancestor playing). Write it as constants with a comment saying how it was measured and how to regenerate it (for example an `#[ignore]` test that prints it, replacing `spike_measure`).
  - **Phase.** The simulation gets each clip's phase from its own `AnimState` with `oxel_anim::clip_elapsed(clip, tick)` modulo the clip's length, which is the same time the renderer samples at. It looks up that clip's table at that phase. During a crossfade it blends the previous and current clips' looked-up offsets with `oxel_anim::fade_weight`, so the light never jumps.
  - **Where it lives.** You choose. `Carry::default` already holds the demo's measured constants and the `oxel-render` tests read it, so keeping the tables in `Carry` (keyed by the clip's `AnimId`, or passed in by the game) lets the 6 cm test live in `oxel-render`. Alternatively, keep the tables in `games/demo` and test there through a public `oxel-render` helper that poses an attached instance. `oxel-render` is already a dev-dependency of the demo. `Carry::third_person` takes the `AnimState` and tick (or the looked-up offset) in place of the fixed `body`.
  - **The criterion 3 test.** Check at every tick of each gait's full cycle and through a crossfade between each pair of neighbouring gaits, in both directions and from every start phase of the old clip, as the spike did: the light from the table versus the posed lamp. Fail above 6 cm. Put each gait's maximum, each crossfade's maximum and the overall maximum in the Handoff. `the_attached_lamp_stays_by_the_carried_light` becomes this test, or is replaced by it.
  - **Rendering.** The light now swings slightly as she moves. Check the third-person goldens for light popping, and check that `make crawl-tour` still meets SPEC 8.6. If the crawl gate fails because of the light's motion, set `status: blocked` with the numbers. Don't rest bones to fix it.
  - **SPEC 7.7 and 5.15.** Describe the world body's arm-only hold, `STEADY` for the viewmodel and first-person body, the attached instance, and the carried light's offset: "the held hand's point in the body's frame for the current clip and phase, from a table measured from the posed clip, blended across crossfades".

## Deliverables
- Arm-only hold for world bodies; the viewmodel's hold unchanged.
- Bone-attached instances in the snapshot and renderer, with a render test; the demo's third-person lamp drawn attached to `hand_r`.
- Updated goldens, `docs/demo.png`, SPEC, and the crawl numbers in the Handoff.

## Steps
- [x] Split the hold: arm-only for world bodies, ancestors at rest for the viewmodel.
- [x] Bone-attached instances; attach the demo's lamp to her hand.
- [x] Spike: measure each gait's best centre and its maximum light-to-lamp distance (round 2: run 6.30, sprint 7.34 cm, so a fixed centre per gait isn't enough).
- [x] Measure the per-gait, per-phase offset table from the posed lamp (all ancestors playing), and replace `spike_measure` with an `#[ignore]` generator.
- [x] The light follows the table by clip phase, blended across crossfades (the second re-evaluation note); the 6 cm test over every tick of each cycle and every crossfade.
- [x] Goldens, `docs/demo.png`, `make crawl-tour`; SPEC 5.15 and 7.7 (the arm-only hold, the attached instance, the phase-keyed light offset).

## Acceptance criteria
1. A render test shows a held world body's pelvis and spine moving with its walk clip (their posed transforms differ across the cycle) while `hand_r`'s rotation relative to `upperarm_r`'s parent chain stays the hold pose.
2. A render test shows an attached instance following its bone: moving the bone moves the instance by the same amount.
3. Over a walk, run and sprint cycle the carried light stays within 6 cm of the drawn lamp; the maximum is in the Handoff.
4. First-person goldens are unchanged; changed third-person goldens and `docs/demo.png` are looked at; `make crawl-tour` meets SPEC 8.6 and its numbers are in the Handoff; `make lint` and `make test` pass.

## Verify
```
cargo test -p oxel-render
cargo test -p oxel-demo
make crawl-tour
```

## Out of scope
- Picking up or dropping items, left-hand holds, attaching to non-skinned instances.

## Progress log
- 2026-11-08 21:03 [runner] round 1 started for builder code-hard
- 2026-11-08 21:13 [builder claude-opus-medium] Blocked on a design question. Done: Snapshot.attached (Attached: instance, parent key, bone name) placed by the renderer from the parent palette (tests/attach.rs passes, criterion 2); HOLD now holds the arm from the shoulder down with clavicle_r at rest, new STEADY flag rests the ancestors for the viewmodel and the first-person shadow body (viewmodel goldens unchanged); demo attaches the lantern to hand_r at Carry.in_hand. Problem: criterion 3 cannot be met as designed. With the arm held in its parent frame and the torso playing, the lamp strays from the rest light by idle 2.2 cm, walk 9.6, run 16.8, sprint 27.1; the best single tuned rest offset still leaves 15.5 cm. Cause: spine_01 carries a constant forward lean per gait (walk 2, run 8, sprint 15 degrees) plus pelvis drop 3 to 8 cm and spine_03 twist 7 degrees. Swept every subset of pelvis, spine_01, spine_03 at rest, arm held in parent frame or in body frame, best single centre: none 15.5 / 8.1; pelvis 12.8 / 6.2; spine_01 8.3 / 4.1; pelvis+spine_01 7.4 / 0.8; spine_03 13.5 / 7.8; pelvis+spine_03 9.8 / 5.8; spine_01+spine_03 4.6 / 4.0; all 0.7 / 0.4. Question for the user: (A) hold the arm in the body frame (counter-rotate the torso) and rest only the spine_01 lean: 4.1 cm, keeps hip bob, chest twist and left arm swing, but criterion 1 then reads hand_r fixed relative to the body, not to clavicle_r; (B) arm in parent frame, rest spine_01 and spine_03: 4.6 cm, keeps only hip bob; (C) keep the WP design and relax the 6 cm bound to about 16 cm with a tuned offset; (D) move the light per gait from the simulation. Recommend A. Next: apply the choice to the hold tables, tune Carry.body, goldens, demo.png, crawl-tour, SPEC 5.15 and 7.7.
- 2026-11-08 21:13 [builder claude-opus-medium] Steps 1 and 2 done as above; step 3 waits for the hold decision
- 2026-11-08 21:13 [builder claude-opus-medium] Bone-attached instances and the demo lantern on hand_r done
- 2026-11-08 21:14 [runner] builder session ran on claude-opus-medium
- 2026-11-08 21:14 [runner] builder reported blocked; a re-evaluation decides whether the block is real
- 2026-11-08 21:14 [runner] re-evaluating: its builder reported itself blocked
- 2026-11-08 21:15 [runner] evaluator session ran on claude-opus-high
- 2026-11-08 21:15 [runner] re-evaluation decided revise
- 2026-11-08 21:15 [runner] round 2 started for builder code-hard
- 2026-11-08 21:15 [runner] fresh builder session: the re-evaluation decided 'revise'
- 2026-11-08 21:16 [runner] builder session ran on claude-opus-medium
- 2026-11-08 21:16 [runner] the previous builder session on claude-opus-medium wrote its handoff (7,319 characters)
- 2026-11-08 21:18 [builder claude-opus-medium] Blocked: the spike shows both configurations leave run and sprint over 6 cm, so per the re-evaluation note I stop. Smallest enclosing ball of the posed lamp (attached instance origin on hand_r at Carry.in_hand, arm held in parent frame from upperarm_r, clavicle_r at rest), Badoiu-Clarkson 20000 iterations, quarter ticks over each cycle (whole ticks give the same). All ancestors playing: idle 1.11 cm, walk 4.53, run 6.30, sprint 7.34; per-gait centres from Carry.body (m): idle (0.000, 0.010, 0.005), walk (-0.001, -0.066, -0.011), run (-0.001, -0.130, -0.040), sprint (-0.001, -0.228, -0.066). Crossfades with the light lerped by oxel_anim fade_weight, fade 8, every start phase of the old clip: idle-walk 4.24, walk-idle 4.53, walk-run 5.04, run-walk 6.30, run-sprint 6.49, sprint-run 7.34. spine_01 at rest for HOLD: idle 1.11, walk 4.52, run 6.29, sprint 7.34; fades 4.30, 4.52, 4.98, 6.29, 6.44, 7.34. Cause: the radius is the sideways swing alone: x spread about the centre walk +-4.1, run +-6.1, sprint +-7.1 cm, from the spine_03 and pelvis yaw swinging the forward-held hand; per-gait offsets remove the lean and drop but cannot follow a swing. Question for the user: accept run 6.3 and sprint 7.3 cm, or rest the yaw (spine_03, losing chest twist), or let the light follow the swing per tick from the clip phase. Spike test spike_measure left in crates/oxel-render/src/renderer.rs tests for the next round; delete it when done. Steps 1 and 2 stay done; nothing else changed this round.
- 2026-11-08 21:18 [runner] builder session ran on claude-opus-medium
- 2026-11-08 21:18 [runner] builder reported blocked; a re-evaluation decides whether the block is real
- 2026-11-08 21:18 [runner] re-evaluating: its builder reported itself blocked
- 2026-11-08 21:20 [runner] evaluator session ran on claude-opus-high
- 2026-11-08 21:20 [runner] re-evaluation decided revise
- 2026-11-08 21:20 [runner] round 3 started for builder code-hard
- 2026-11-08 21:20 [runner] fresh builder session: the re-evaluation decided 'revise'
- 2026-11-08 21:21 [runner] builder session ran on claude-opus-medium
- 2026-11-08 21:21 [runner] the previous builder session on claude-opus-medium wrote its handoff (5,572 characters)
- 2026-11-08 21:26 [builder claude-opus-medium] Per-tick light offset tables measured from the posed lamp (print_carry_tables, ignored generator, replaces spike_measure); Carry.clips with HeldOffsets, body_offset by clip phase blended by fade_weight; demo light follows it; 6 cm test passes, overall max 1.11 cm. Next: goldens, demo.png, crawl-tour, SPEC.
- 2026-11-08 21:39 [builder claude-opus-medium] Orchestrator layering fixes in progress: demo carry values and gait tables moved to games/demo/src/carry.rs (carry(), HELD_BONE), Carry has no Default; public oxel_render::HeldPoser and held_offsets added next to hold_pose; renderer 6 cm test removed pending its move to games/demo/tests/carry.rs. Workspace compiles. Next: demo carry test, SPEC 7.7 mention, Handoff update, verify.
- 2026-11-08 21:39 [runner] builder session ran on claude-opus-medium
- 2026-11-08 21:39 [runner] builder session handed off (your context reached 182,112 tokens (the handoff point is 180,000)); round not counted; a fresh session continues from its handoff
- 2026-11-08 21:39 [runner] round 3 started for builder code-hard
- 2026-11-08 21:48 [builder claude-opus-medium] Layering move finished: demo carry tables in games/demo/src/carry.rs, generator print_carry_tables and the 6 cm test in games/demo/tests/carry.rs (overall max 1.11 cm, generator output matches the constants), new attach test checks HeldPoser matches the drawn lamp, SPEC 7.7 names held_offsets. make lint and make test pass. Next: verify.
- 2026-11-08 21:48 [builder claude-opus-medium] Goldens, demo.png, crawl-tour (anchored 7.2140 crawl, 0.4615 shimmer) and SPEC 5.15 and 7.7 done.
- 2026-11-08 21:51 [runner] builder session ran on claude-opus-medium
- 2026-11-08 21:51 [runner] verification skipped: the builder's wpo verify passed on this tree (only the WP file changed since)
- 2026-11-08 22:01 [runner] reviewer session ran on claude-opus-high
- 2026-11-08 22:01 [runner] verified and review passed; done

## Re-evaluation
### After round 1 (claude-opus-high, 2026-11-08 21:15)
I've revised the WP file instead of passing the builder's question to you.

**Why the builder stopped:** the WP assumed the hand would move only "a few centimetres" with her torso, and the builder's measurements show it doesn't. Each gait's clip has a constant forward lean on `spine_01` (walk 2°, run 8°, sprint 15°) and drops the pelvis 3 to 8 cm. So no single fixed `Carry::body` offset keeps the lamp within 6 cm of the light across all gaits; the best one still leaves 15.5 cm. The real cause is that the WP gives the light one fixed offset, not the hold design itself.

**Why I didn't take the builder's options:**
- **A** (the builder's pick) holds the arm in the body frame, which breaks criterion 1: "`hand_r`'s rotation relative to `upperarm_r`'s parent chain stays the hold pose".
- **B** rests the spine, so she loses the torso sway the Goal asks for.
- **C** loosens the 6 cm bound in criterion 3, and I can't weaken a criterion.

**What the next round does:** a version of the builder's option D.
- The simulation already picks a clip for each gait, so it also picks a light offset for each gait (idle, walk, run, sprint). Each offset is the point that keeps the lamp closest to the light over that gait's cycle, measured once and written in as constants.
- When she changes gait, the light blends between the two offsets at the same rate as the animation crossfade, so it never jumps.
- The simulation still places the light and never reads bones, and the result is still deterministic and in the dump. This fits the SPEC 7.7 change you already approved ("the held hand's point in the body's frame", now one per gait).
- Round 1's hold split stays: the world body holds from `upperarm_r` down with `clavicle_r` at rest, and the first-person arms keep the old steady hold.

**New steps:**
1. A short measurement first, with her whole torso playing the clip.
2. Only if some gait is still over 6 cm, hold `spine_01` at rest as well. That still meets criterion 1 and keeps the hip bob and sway.
3. A test that fails if the lamp ends up more than 6 cm from the light, run over every tick of each gait's cycle and over each gait change.
4. Then the goldens, `docs/demo.png`, `make crawl-tour` and the SPEC updates.

If both setups still leave a gait over 6 cm, the builder blocks again with the per-gait numbers rather than picking another design.

DECISION: revise
### After round 2 (claude-opus-high, 2026-11-08 21:20)
I've revised WP-0016 again. The builder's block is real, but it comes from the WP's design, not from the work, so the next round gets a different design rather than a question for you.

**Why it's still over 6 cm:** the round 2 spike shows that a fixed light offset per gait fixes the forward lean and the hip drop, but not the side-to-side swing. As her pelvis and upper spine twist, the hand she holds in front of her swings sideways by up to ±4.1 cm at a walk, ±6.1 at a run and ±7.1 at a sprint. A fixed point can't follow that. With the best offset per gait, run still reaches 6.30 cm and sprint 7.34. Holding the lower spine (`spine_01`) at rest as well changes nothing, because that bone only carries the lean.

**What I did with the builder's options:**
- **Accept 6.3 and 7.3 cm:** rejected, because it weakens criterion 3.
- **Hold the twist at rest:** rejected, because it takes away part of the "whole gait" the Goal asks for.
- **Have the light follow the clip's phase:** chosen, because it meets the Goal and all four criteria.

**What the next round does:**
- **Offset table:** each gait gets a table of light offsets in the body's frame, one per tick of its cycle (walk 48, run 40, sprint 34 ticks). Idle can keep its single offset, since it only strays 1.11 cm. The tables are measured once from the drawn lamp and written as constants, with a test that regenerates them.
- **Following the clip:** the simulation finds each clip's current tick from the animation state it already owns. During a gait change it blends the two tables with the same weight as the animation crossfade, so the light never jumps.
- **Still in the rules:** the simulation never reads render state or computes bones, and the light stays deterministic and in the dump.
- **The 6 cm test:** it checks every tick of each cycle and every gait change in both directions, and fails above 6 cm.
- **Lighting and crawl:** the light now swings a little as she moves, so the builder checks the third-person goldens for light popping. If that motion breaks the `make crawl-tour` gate, the builder blocks with the numbers instead of freezing bones.
- **SPEC 7.7 and 5.15** will describe the light offset as following the clip and phase. That goes a step past the "one point per gait" wording from the first re-evaluation. I've treated it as inside the SPEC change you approved, since it's the same idea sampled more finely.

The acceptance criteria are unchanged. The spike step is ticked off with its numbers, and the remaining work is split into three steps.

DECISION: revise

## Review
### Review 1, round 3 (claude-opus-high for review, 2026-11-08 22:01)
No ledger findings were open, and I found nothing blocking. Below is what I checked and the non-blocking notes.

**Commands I ran and their results**
- **`make lint`:** clean.
- **`make test`:** no failures. Every `test result` line says `ok`, and a re-run filtered for `FAILED`, `panicked` and `error` printed nothing.
- **`cargo test -p oxel-demo --test carry -- --include-ignored --nocapture`:** both tests pass.
  - The printed maxima match the Handoff table exactly (cm): idle 1.11, walk and run 0.01, sprint 0.01; crossfades 1.11 / 1.04, 0.30 / 0.29, 0.44 / 0.44; overall 1.11.
  - The `print_carry_tables` output matches the constants in `games/demo/src/carry.rs`. I spot-checked one entry from each end of the walk and sprint tables.
- **Goldens:** `git status` shows only `tour-359/400/539/580/600/604/640.png` and `docs/demo.png` changed. The tour script switches camera at ticks 350 and 660, so every changed frame is third person. First-person frames 000, 120, 200, 349 and 720, `tour-720.ron`, and the viewmodel goldens are unchanged. In the current 359, 539, 600 and `docs/demo.png`, the lantern is in her hand next to her body.
- **Not re-run:** `make crawl-tour`, as the review instructions say not to repeat long runs.

**Acceptance criteria**
1. Met. `a_held_world_body_keeps_its_gait_above_the_arm` (`crates/oxel-render/tests/attach.rs:193`) checks that the pelvis and `spine_03` move more than 0.01 across the walk. It also checks that `hand_r` relative to `clavicle_r` (the parent of `upperarm_r`) matches the steady hold within 1e-3 at every sampled tick.
2. Met. `an_attached_instance_follows_its_bone` (`attach.rs:267`) checks that moving the body moves the lamp by exactly the step, and that the walk's hand swing moves it by the same amount.
3. Met. `the_carried_light_follows_the_attached_lamp` covers:
   - quarter ticks over each gait's full cycle;
   - crossfades between neighbouring gaits, in both directions, from every start phase of the old clip;
   - the `Carry::fade_weight` copy, which it checks against `oxel_anim::fade_weight` at every tick.
4. Met as far as I can tell: first-person goldens are unchanged and lint and test pass. I took the crawl numbers from the Handoff without re-running them.

**Code checks with no problems found**
- **Sample time:** `Carry::clip_offset` uses the same clock as `oxel_anim::clip_elapsed` and `clip_time` for looped clips.
- **Light tick:** `step_player` passes `Tick(sim.tick + 1)`. That matches `SimRunner`, which advances `sim.tick` and then stamps the snapshot (`crates/oxel-core/src/game.rs:105-110`).
- **Snapshot tick:** `Frame::sample_tick` matches the test's light model.
- **Hold split:** `hold_pose` with `steady = false` still applies the table bones. With `clavicle_r` at rest in the table, `STEADY` gives the same result as before, which fits the unchanged viewmodel goldens.
- **Pose cache:** the cache key includes `Hold`.
- **Determinism:** there are no hash maps, no wall-clock reads and no banned float methods in `Carry`.
- **Try it:** both commands exist and work. The key bindings (Ctrl walk, Shift sprint, V camera) match `games/demo/src/lib.rs:25-35`.
- **Files outside the WP:** neither `README.md` nor `Cargo.lock` changed. The fix in `record.rs` (pressing V instead of C) is inside the WP's `games/demo/**` paths.

FINDING R1-F1 NON-BLOCKING SPEC.md:234
  Basis: Spec drift. SPEC 5.7 is the simulation-to-render boundary, and its `Snapshot` listing doesn't show the new `attached: Vec<Attached>` field, which SPEC 5.15 now describes. Someone reading 5.7 would not know that held items cross the boundary as bone attachments.
  Problem: The `pub struct Snapshot` block lists `instances`, `lights`, `viewmodel` and `environment` but not `attached`.
  Fix: Add `pub attached: Vec<Attached>, // models hung from a skinned instance's bone (5.15)` to the 5.7 listing.

FINDING R1-F2 NON-BLOCKING crates/oxel-core/src/snapshot.rs:327
  Basis: This is a generic engine feature ("a game can attach any model to any named bone"). For a clip with `looped: false`, the renderer clamps the clip time (`oxel_anim::clip_time`) but `Carry::clip_offset` always wraps with `rem_euclid`. After the clip ends, the light would jump back to the table's start while the body holds its last frame. The demo's gait clips all loop, so nothing goes wrong today.
  Problem: The table lookup assumes a looping clip, and neither `HeldOffsets` nor `held_offsets` says so.
  Fix: Document that `HeldOffsets` is for looped clips, or store `looped` in `HeldOffsets` and clamp the same way `clip_time` does.

FINDING R1-F3 NON-BLOCKING crates/oxel-render/src/renderer.rs:873
  Basis: The 6 cm guarantee is only tested for the finest animation band. A held body far enough away to land in a stepped band (SPEC 7.9) is posed at a snapped sample tick, while the light follows every tick. The lamp then trails the light by up to one band step of motion. The demo's third-person player is always close to the camera, so this doesn't happen now.
  Problem: SPEC 7.7's new sentence says the table keeps the lamp within the light grid's step of the light. That holds only in band 0, and the spec doesn't say so.
  Fix: Note in SPEC 7.7 that the bound applies to the near band, or keep a held body's band at least as fine as its light needs.

VERDICT: PASS

## Try it
```
make run
# Press V for third person, then walk (W with Ctrl), run (W) and sprint (W with Shift).
# Her hips bob and her torso sways and leans with each gait, and her left arm swings.
# Only her right arm holds still, the lantern stays in her right hand, and its glow follows it.
# Press V again: in first person the arms and lantern hold steady before the eye, as before.
cargo test -p oxel-demo --test carry the_carried_light_follows_the_attached_lamp -- --nocapture
# Prints each gait's and each crossfade's largest light-to-lamp distance; all are under 0.06 m.
```

## Handoff
Round 3 (builder): done. I followed the second re-evaluation note: the light follows a table of offsets keyed by clip phase.

**Design.** `oxel_core::HeldOffsets { anim, offsets: &'static [DVec3] }` is one clip's body-frame light offsets from the feet, one per tick of its loop, lerped between ticks. A single entry holds for the whole clip, which is what idle uses. `Carry.clips` holds these tables. `Carry` has no `Default`: the engine holds no demo values. The demo's carry is `oxel_demo::carry::carry()` in `games/demo/src/carry.rs` (with `HELD_BONE = "hand_r"`), and its tables are idle 1 entry, walk 48, run 40, sprint 34, keyed by `assets::anim::*`. The engine tests (`tests/viewmodel.rs`, `hold_pose_grips_the_carried_lamp`) use fixture literals. `Carry::body` is now only the rest point, used for a clip without a table. `Carry::body_offset(anim, tick)` looks up each clip at `(tick - start).max(0) * speed`, looped, as `oxel_anim::clip_elapsed` and `clip_time` do. It blends the previous clip's offset in with `Carry::fade_weight`, a copy of `oxel_anim::fade_weight`, because the simulation does not depend on oxel-anim; the test asserts the two are equal at every tick it checks. `Carry::third_person(feet, facing, anim, tick)` replaces the fixed offset. The demo's `step_player` passes the player's `AnimState` and `Tick(sim.tick + 1)`, the tick of the snapshot it produces, which is the one the renderer poses her at. The simulation still never computes bones, and the light stays in the dump.

**Measurement.** The engine measures tables with the public `oxel_render::held_offsets`, built on `oxel_render::HeldPoser`, which poses a body on the CPU with the renderer's own `pose` and `attach`. The new test `the_held_poser_measures_the_drawn_lamp` (in `crates/oxel-render/tests/attach.rs`) checks that `HeldPoser::place` equals the renderer's drawn `attached_placement` for a walking `HOLD` body, to 0.1 mm. The tables were measured once by `print_carry_tables`, an `#[ignore]` test in `games/demo/tests/carry.rs` that replaces `spike_measure`. It prints the lamp attached to `hand_r` at `Carry::in_hand` at each whole tick, with a `HOLD` world body: the arm held in its parent frame from `upperarm_r` down, `clavicle_r` at rest, every ancestor playing. Idle is the centre of the smallest ball around its cycle. To regenerate the tables: `cargo test -p oxel-demo --test carry print_carry_tables -- --ignored --nocapture`. Its output matches the constants.

**Criterion 3.** `the_carried_light_follows_the_attached_lamp` (in `games/demo/tests/carry.rs`) replaces `the_attached_lamp_stays_by_the_carried_light`. It compares the light the renderer draws with the posed lamp. The drawn light is the lerp of the snapshots' table lights at ticks k and k+1; the posed lamp is sampled at k + q/4. It checks quarter ticks over one full cycle of each gait, started at tick 7, and a fade of 8 between neighbouring gaits in both directions, from every start phase of the old clip, covering the tick before the switch through past the fade's end. It fails above 6 cm, and it fails at 0.27 m against the old single `Carry::body`. Measured maxima (cm):

| case | max |
|------|-----|
| idle | 1.11 |
| walk | 0.01 |
| run | 0.01 |
| sprint | 0.01 |
| idle to walk / walk to idle | 1.11 / 1.04 |
| walk to run / run to walk | 0.30 / 0.29 |
| run to sprint / sprint to run | 0.44 / 0.44 |
| overall | 1.11 |

No `spine_01` fallback was needed. For the record, round 2's numbers for both configurations with a single centre per gait were idle 1.11, walk 4.53 / 4.52, run 6.30 / 6.29 and sprint 7.34 / 7.34 cm (all ancestors playing / `spine_01` at rest); the chosen configuration is all ancestors playing.

**Criteria 1 and 2.** These are in `crates/oxel-render/tests/attach.rs`, from round 1: `a_held_world_body_keeps_its_gait_above_the_arm` and `an_attached_instance_follows_its_bone`. Both pass.

**Goldens.** `make golden` rewrote only third-person tour frames: 359, 400, 539, 580, 600, 604 and 640. The first-person tour frames and the viewmodel goldens are unchanged. I looked at each changed frame. The lantern sits in her right hand, where it is visible in 359, 539 and 600, and her torso leans and sways with the run and sprint. The table is continuous across the loop and blended through fades, so the light never jumps; I saw no popping. `docs/demo.png` was rendered with `oxel-demo headless --script tour --ticks 540 --shots 539 --display 960x540` (display-000539.png), looked at, and copied to `docs/demo.png` (approval WP-0016-A1). Moving the tables into the demo kept their values, so the goldens and the crawl numbers did not need re-running.

**Crawl (SPEC 8.6).** From `make crawl-tour`, over 720 frames: anchored 7.2140% crawl, 0.4615% shimmer, 70 rebases; naive 8.2180% crawl, 0.4866% shimmer. Anchored is no worse than naive, and shimmer is under 0.75%.

**Also fixed.** `games/demo/tests/record.rs` still pressed C for the camera, but 987ff9b moved the toggle to V, so `a_recorded_session_replays_headless_to_the_same_dump` failed before this round (0 toggles). It now presses V. I also removed round 1's leftover `let _ =` lines and the unused `IDLE` in `tests/attach.rs`.

**SPEC.** 5.15 describes `HOLD` (arm from `upperarm_r`, `clavicle_r` at rest, the rest of the body playing), `STEADY` for the viewmodel and the first-person body, and a new bullet on attached instances. 7.7 adds `STEADY` to the Arms bullet and describes the carried light's third-person offset as "the held hand's point in the body's frame for the current clip and phase, from a table measured from the posed clip, blended across crossfades", with the lamp drawn as an attached instance, and names `oxel_render::held_offsets` / `HeldPoser` as the tool a game measures its tables with.

### Round 2
Round 2 (builder): blocked at step 3. The spike measured both configurations, and run and sprint stay over 6 cm in both, so the re-evaluation note says to stop here (numbers are in the Progress log, 21:18). Short version, largest distance to the best per-gait centre (cm):

| gait   | all ancestors playing | `spine_01` at rest |
|--------|-----------------------|--------------------|
| idle   | 1.11                  | 1.11               |
| walk   | 4.53                  | 4.52               |
| run    | 6.30                  | 6.29               |
| sprint | 7.34                  | 7.34               |

Crossfades (fade 8, light blended by `oxel_anim::fade_weight`) reach at most the larger gait's radius (the worst is sprint to run, 7.34). What sets the radius is the sideways swing: x spread ±4.1 / ±6.1 / ±7.1 cm for walk / run / sprint, from the pelvis and `spine_03` yaw swinging the hand held out in front of her. Per-gait offsets take care of the lean and the drop, but no fixed offset can follow a side-to-side swing. Resting `spine_01` changes nothing, because it only carries the lean.

State of the tree: steps 1 and 2 from round 1 are unchanged (see the round 1 handoff in the Progress log). The test `spike_measure` (with its helper `spike_ball`) in the `crates/oxel-render/src/renderer.rs` tests prints these numbers; delete it once a design is chosen. `the_attached_lamp_stays_by_the_carried_light` still fails against the single `Carry::body`. Per-gait `Carry` offsets have not been written.

Options for the user: (1) accept run 6.3 and sprint 7.3 cm; (2) also rest the yaw (`spine_03` and/or the pelvis yaw), which loses the chest twist; (3) have the simulation move the light with the clip's swing at each tick, from the clip phase (a table of offsets per gait per tick). That's deterministic and never reads bones, but it's a larger change to SPEC 7.7.
