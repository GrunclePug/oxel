---
id: WP-0013
title: Draw first-person arms and a carried light
milestone: M2
lane: m2
status: done
depends_on: [WP-0012]
builder: code-hard
reviewer: review
owns: [crates/oxel-render/**, crates/oxel-core/src/snapshot.rs, crates/oxel-core/src/lib.rs, crates/oxel-asset/src/body.rs, crates/oxel-app/src/headless.rs, games/demo/**, docs/demo.png, SPEC.md, README.md]
delegate: none
mode: single
skills: []
---

## Goal
In first person the player sees her own arms holding a light that lights the world (M2 step 7, SPEC 7.7 and 5.15), drawn by the viewmodel pass with the camera's own field of view, deterministic and pixel-stable while turning.

## Context
- SPEC 7.7 (viewmodel pass: clears depth, draws camera-attached instances with the true camera orientation and its own FOV, mapped through the inverse display transform so it sits on the canvas's pixel grid; same lights and toon bands). SPEC 5.13 (first person: the body is `SHADOW_ONLY` and the viewmodel is drawn instead). SPEC 5.15 ("First person: the viewmodel pass draws the same body's arms, posed by the same sampler").
- `Snapshot.viewmodel: Vec<Instance>` exists but nothing draws it yet (`crates/oxel-render/src/frame.rs` only copies it). Skinned rendering and the joint palette are WP-0007's; animation LOD WP-0008's.
- The arms: draw the player's own body in the viewmodel pass, keeping only triangles whose vertices are mostly weighted to the arm chains (`clavicle_*`, `upperarm_*`, `lowerarm_*`, `hand_*` and the fingers), an index subset computed once per body at load. They are posed by the same `AnimState` as the body plus a first-person hold pose for the light hand.
- The carried light: the simulation owns lights, and the hand's pose exists only in the renderer, so the light's position is computed in the simulation, deterministically: in first person at a fixed offset from the eye (right, forward, below: where the right hand holds it), in third person at the body's right hand height and side. A small lamp model is drawn at the same place: in the viewmodel in first person, as a world instance in third person. Its warm light lights the world and casts shadows like any point light.
- The demo carries the light from the start of its tour; goldens and `docs/demo.png` (tour frame 539, 3x) change and must be looked at. The crawl gate (`make crawl-tour`, SPEC 8.6) must still hold with arms and light in view: turning in first person is the case the anchored canvas exists for.
- Orchestrator note (after review 1, R1-F3): the hold pose applies to the carrying body everywhere, not only to the viewmodel arms: the world body (drawn in third person, `SHADOW_ONLY` in first) holds the lamp with the same right-arm pose, so in third person her right hand stays on the lamp while the rest of her walks or runs, and in first person her shadow's arm matches the viewmodel. Make the third-person lamp follow that hand's held position (a fixed offset in the body's frame is fine, since the held arm doesn't swing). Look at a third-person golden of her walking with the lamp.
- Update SPEC 7.7 / 5.15 where the arms and the carried light's placement need wording; this is the design the user approved.
- **Re-evaluation note (2026-11-08).** The round-1 block was real, and the spec already settles it. SPEC 8.4 says the crawl metric covers "Static geometry and static lights only", and SPEC line 321 says a crawl run holds each light at what it first had. The crawler (`Crawler::steady`, `crates/oxel-app/src/headless.rs:157`) holds colour and radius but not position, so the carried light's motion was counted as shimmer. `crates/oxel-app/src/headless.rs` is now in owns (no other WP owns it). Fix it there, render-side only: `steady` also holds each light's `pos` at the position it first had for that key, the same way it holds colour and radius. Do not drop lights per frame: a light vanishing between two measured frames is itself shimmer. Do not add a field to `PointLight` either, because that touches `oxel-tool` files outside owns. Update the doc comment and SPEC line 321 to say that position is held too. The simulation, its dumps, the goldens and `docs/demo.png` stay unchanged, because the crawler only alters the snapshots it measures. Then rerun `make crawl-tour` with the lantern lit as shipped. Do not edit `LANTERN` to turn it off. Put the anchored and naive numbers in the Handoff. Expect about 7.2% crawl and 0.46% shimmer, which meets the 0.75% ceiling. Criterion 3 is unchanged: the arms, the lamp model and the lit lantern all stay in the tour. Then run `make lint` and `make test`, and finish step 4.

## Deliverables
- The viewmodel pass with its own FOV, the arms subset of a body, the hold pose, and the carried light with its lamp model, in the engine; the demo using them.
- Render tests with goldens: first-person arms and lamp at rest and walking, the light lighting a wall, and turning (two consecutive frames); updated tour goldens and `docs/demo.png`; the crawl report's numbers in the Handoff.

## Steps
- [x] Draw `Snapshot.viewmodel` in its own pass with its own FOV on the canvas grid.
- [x] Build each body's arm subset; pose the arms and the light hand.
- [x] Place the carried light in the simulation and draw its lamp; wire the demo.
- [x] Goldens, tour, `docs/demo.png`, `make crawl-tour`.

## Acceptance criteria
1. In first person the player's arms and the lamp are drawn in front of the camera with their own FOV, never clipped by walls (depth cleared), and the lamp's light lights the world and casts shadows; render goldens show it.
2. The carried light's position is part of the simulation's dump and is identical across runs; in third person it moves with the body.
3. `make crawl-tour` meets the SPEC 8.6 targets with arms and light in view; the numbers are in the Handoff.
4. Every existing golden that does not show the carried light is unchanged; `make lint` and `make test` pass.

## Verify
```
cargo test -p oxel-render
cargo test -p oxel-demo
make crawl-tour
```

## Out of scope
- Picking up or dropping the light, other held items, hit queries and melee (steps 8 and 9).

## Progress log
- 2026-11-08 18:37 [runner] round 1 started for builder code-hard
- 2026-11-08 18:45 [builder claude-opus-medium] arms subset in oxel-asset body.rs with test; Carry and ARMS/HOLD flags in oxel-core snapshot.rs; renderer has viewmodel_vfov config, hold pose, arm index subset, vm frame buffer and bind groups; next the vm pass in render, demo wiring, goldens, crawl-tour
- 2026-11-08 18:45 [runner] builder session ran on claude-opus-medium
- 2026-11-08 18:45 [runner] builder session handed off (your context reached 182,641 tokens (the handoff point is 180,000)); round not counted; a fresh session continues from its handoff
- 2026-11-08 18:45 [runner] round 1 started for builder code-hard
- 2026-11-08 18:47 [builder claude-opus-medium] viewmodel pass drawn in renderer with own FOV, depth cleared, no shadows on vm; next hold pose tuning test and demo wiring
- 2026-11-08 19:01 [builder claude-opus-medium] hold pose tuned with test, arms subset posed, demo carries a lantern (model, Lamp entity, viewmodel and world instance, demo test the_lantern_is_carried passes); render test file viewmodel.rs written but not yet compiled or run; next goldens, tour, docs/demo.png, crawl-tour
- 2026-11-08 19:02 [runner] builder session ran on claude-opus-medium
- 2026-11-08 19:02 [runner] builder session handed off (your context reached 180,346 tokens (the handoff point is 180,000)); round not counted; a fresh session continues from its handoff
- 2026-11-08 19:02 [runner] round 1 started for builder code-hard
- 2026-11-08 19:05 [builder claude-opus-medium] step 3 done: carried lantern placed by Carry in the sim, lamp drawn, demo wired; viewmodel tests compile, existing render goldens unchanged; next bless goldens, tour, demo.png, crawl-tour
- 2026-11-08 19:11 [builder claude-opus-medium] blocked on criterion 3: make crawl-tour shimmer is 1.2539 anchored and 1.2911 naive (crawl 8.79 and 9.99) because the carried light moves with the eye; with its light off it is 0.4604 and 0.4854, crawl 7.20 and 8.21, so arms and lamp in view hold the gate. SPEC 8.4 says static lights only, but Crawler::steady in crates/oxel-app/src/headless.rs (outside owns) does not hold light positions. Need either oxel-app/src/headless.rs added to owns so the crawler drops moving lights, or acceptance of the lit numbers. Goldens, demo.png, SPEC, README, lint done; see Handoff
- 2026-11-08 19:11 [runner] builder session ran on claude-opus-medium
- 2026-11-08 19:11 [runner] builder reported blocked; a re-evaluation decides whether the block is real
- 2026-11-08 19:11 [runner] re-evaluating: its builder reported itself blocked
- 2026-11-08 19:12 [runner] evaluator session ran on claude-opus-high
- 2026-11-08 19:12 [runner] re-evaluation decided revise
- 2026-11-08 19:12 [runner] round 2 started for builder code-hard
- 2026-11-08 19:12 [runner] fresh builder session: the re-evaluation decided 'revise'
- 2026-11-08 19:13 [runner] builder session ran on claude-opus-medium
- 2026-11-08 19:13 [runner] the previous builder session on claude-opus-medium wrote its handoff (3,435 characters)
- 2026-11-08 19:14 [builder claude-opus-medium] crawler now holds each light position as first seen, SPEC 321 and doc comment updated; next make crawl-tour with lantern lit
- 2026-11-08 19:18 [builder claude-opus-medium] crawl-tour lit passes: anchored 7.2064 crawl 0.4605 shimmer, naive 8.2091 and 0.4854; lint clean, make test passes; handoff updated; next wpo verify
- 2026-11-08 19:22 [runner] builder session ran on claude-opus-medium
- 2026-11-08 19:22 [runner] verification skipped: the builder's wpo verify passed on this tree (only the WP file changed since)
- 2026-11-08 19:25 [runner] reviewer session ran on claude-opus-high
- 2026-11-08 19:25 [runner] review 1 requested changes: R1-F1, R1-F2
- 2026-11-08 19:25 [runner] round 3 started for builder code-hard
- 2026-11-08 19:25 [runner] continuing builder session 66eb64ac-fe49-47d1-893b-8cca4075c187 on claude-opus-medium (41,030 tokens of context)
- 2026-11-08 19:34 [builder claude-opus-medium] round 3: R1-F1 Try it fixed, R1-F2 viewmodel writes debug_mask bit 1 and SPEC row restored, world body held (orchestrator note) with Carry body at the held grip, goldens and demo.png re-blessed and viewed, crawl-tour anchored 7.2131 and 0.4617; next wpo verify
- 2026-11-08 19:37 [runner] builder session ran on claude-opus-medium
- 2026-11-08 19:37 [runner] verification skipped: the builder's wpo verify passed on this tree (only the WP file changed since)
- 2026-11-08 19:38 [runner] reviewer session ran on agy-opus-5.5-high
- 2026-11-08 19:38 [runner] verified and review passed; done

## Re-evaluation
### After round 1 (claude-opus-high, 2026-11-08 19:12)
I'm revising the WP rather than escalating: the builder's block is real, but it's a gap in the WP file, not a capability problem.

**What's wrong:** everything is done except acceptance criterion 3. With the lantern lit, `make crawl-tour` measures 1.25% shimmer, over the 0.75% ceiling in SPEC 8.6. With the lantern's light turned off, the arms and lamp model still in view, the tour measures 0.46% shimmer and 7.20% crawl, which passes. The excess comes from the carried light moving with the eye.

**Why the spec already settles it:** SPEC 8.4 says the metric covers "Static geometry and static lights only". SPEC line 321 says a crawl run holds each light as it first was. The crawler in `crates/oxel-app/src/headless.rs:157` holds each light's colour and radius but not its position, so the carried light falls outside what the metric is meant to measure. That file was not in the WP's owns, and no other WP owns it.

**What I changed in the WP file:**
- Added `crates/oxel-app/src/headless.rs` to owns.
- Added a re-evaluation note to Context telling the next builder to:
  - make the crawler also hold each light's position at the first one seen, as it already does for colour and radius;
  - not drop moving lights frame by frame, since a light vanishing between two measured frames is itself shimmer;
  - not add a field to `PointLight`, since that would touch `oxel-tool` files outside owns;
  - update the comment there and SPEC line 321 to say position is held too;
  - rerun `make crawl-tour` with the lantern lit as shipped and put the numbers in the Handoff, then run `make lint` and `make test`.

The change only affects the frames the crawler measures, so the simulation, its dumps, the goldens and `docs/demo.png` stay as they are. Criterion 3 is not weakened: the arms, the lamp model and the lit lantern all stay in the tour.

DECISION: revise

## Review
### Review 1, round 2 (claude-opus-high for review, 2026-11-08 19:25)
I found two blocking problems, so this review asks for changes. Everything else checked out: `make lint` is clean, the `oxel-asset`, `oxel-core` and `oxel-app` tests pass, and `target/crawl-tour/anchored/crawl.txt` shows exactly the numbers in the Handoff (crawl 7.2064, shimmer 0.4605, 70 rebases, 594 crawling frames).

The ledger had no open findings, so there are no rulings.

FINDING R1-F1 BLOCKING docs/plan/wp/WP-0013-viewmodel-and-light.md:106
  Basis: a Try it command that doesn't start the game: `make run`. The review rule says "a wrong or missing command is BLOCKING".
  Problem: `make run` runs `cargo run -p oxel-demo --` with empty `ARGS`. `oxel-demo` needs a subcommand, so it prints its usage and exits. I ran `target/debug/oxel-demo` and got "Usage: oxel-demo <COMMAND>" with exit code 2, and no window opened. WP-0010's review raised the same problem (its R1-F1), and that WP fixed it with `make run ARGS=play`. The comment line also says "the camera key" without naming it; it's `C` (README.md:66).
  Fix: use `make run ARGS=play`, and say "Press C (third person)".

FINDING R1-F2 BLOCKING SPEC.md:452, SPEC.md:496
  Basis: project CLAUDE.md says "`SPEC.md` is the approved design … Changing what the spec says needs my approval; implementation details it leaves open don't." The WP only allows SPEC edits "where the arms and the carried light's placement need wording" (Context), in 7.7 and 5.15. The `debug_mask` row is neither.
  Problem: the approved row read "Bit 0: static geometry; bit 1: viewmodel". This WP rewrote it to "bit 1 reserved (the viewmodel leaves it, 7.7)" so the spec matches code that never sets bit 1. The new 7.7 "Depth only" bullet is also wrong about the code:
  - It says the pass "leaves `debug_mask` as the world left it". In fact the viewmodel pass uses the world and skin pipelines, whose mask target has `ColorWrites::ALL` (renderer.rs:1704). The shader writes `out.mask = in.flags & FLAG_STATIC` (world.wgsl:228), so every viewmodel pixel overwrites the mask with 0.
  - It says "Viewmodel pixels are the ones nearer than the world's nearest surface". That fails in the WP's own vm-close-wall case: the lantern at about 0.5 m is drawn over a wall at 0.3 m.

  The crawl metric only reads bit 0 (crawl.rs:99, 144, 171), so implementing bit 1 changes no measured numbers.
  Fix: put bit 1 back in the row and make the viewmodel pass write it. One way is a viewmodel flag in `GpuInstance.params` that the shader ORs into the mask as `2u`; all of that is inside `crates/oxel-render/**`. Then reword the "Depth only" bullet to describe what the code actually does.

FINDING R1-F3 NON-BLOCKING games/demo/src/lib.rs:339-389
  Basis: visual correctness of the feature; the WP Goal and SPEC 7.7 say the lamp is "where the right hand holds it".
  Problem: `HOLD` is only set on the viewmodel arms. Two things follow:
  - In third person the world body plays the walk and run clips unheld, while the lantern sits at a fixed offset from her feet (`Carry::body`). Her swinging right hand moves away from the lamp it is meant to carry.
  - In first person the body (`SHADOW_ONLY`, unheld) casts the shadow of a swinging, empty right arm.
  Fix: set `InstanceFlags::HOLD` on the player's world instance too, and tune `Carry::body` to the held hand. The pose cache already keys on `hold`.

FINDING R1-F4 NON-BLOCKING crates/oxel-render/tests/viewmodel.rs:241-261
  Basis: a test gap for the WP's "arms and lamp at rest and walking" deliverable.
  Problem: the test asserts `vm-rest == vm-walk`. The left arm is never in view and the held arm is fully overridden, so the walking golden adds nothing the rest golden doesn't already cover. A broken clip sampler for the arms would still pass.
  Fix: add one case where an animated, non-held bone is in view, such as a frame with no `HOLD` or one where the left arm swings into frame. Assert that its pixels differ from rest.

FINDING R1-F5 NON-BLOCKING crates/oxel-render/src/renderer.rs:1514-1516
  Basis: the Rust guidelines say "Handle each error once: log it or return it". This code does neither.
  Problem: if `sample_clip` fails, `hold_pose` silently returns an empty pose. Every `HOLD` instance then plays its clip unheld with no warning, unlike the `log::warn!` used for the other pose errors in `render`.
  Fix: return the error from `pack_bodies`, or log it once there.

ORCHESTRATOR: none.

VERDICT: CHANGES_REQUESTED
### Review 2, round 3 (agy-opus-5.5-high for review, 2026-11-08 19:38)
RULING R1-F1 RESOLVED: Try it now runs `make run ARGS=play`, which the Makefile turns into `cargo run -p oxel-demo -- play` (Makefile:25-26), and it says "Press C (third person)". The second command, `cargo test -p oxel-render --test viewmodel`, points at a test file that exists (`crates/oxel-render/tests/viewmodel.rs`).

RULING R1-F2 RESOLVED: the fix holds up in four places:
- **Spec row:** SPEC.md:452 again reads "Bit 0: static geometry; bit 1: viewmodel".
- **Viewmodel instances:** they pass `MASK_VIEWMODEL` (2) in `params.w` (renderer.rs viewmodel loop).
- **World instances:** they pass 0 (renderer.rs:861 and :900).
- **Shaders:** world.wgsl:98 and world_skin.wgsl pass the value to the fragment shader, which ORs it in: `out.mask = (in.flags & FLAG_STATIC) | in.mask`.

The 7.7 "Depth only" bullet now matches the code. `walls_never_clip_the_viewmodel` checks that bit 1 marks exactly the viewmodel pixels and that they read 2 over the 0.3 m wall. The crawl metric reads only bit 0, and the re-pinned `static_pipeline_is_unchanged` hash comes with a note explaining why. `cargo test -p oxel-render --lib hold_pose` passes. `target/crawl-tour/anchored/crawl.txt` reads "crawl 7.2131 shimmer 0.4617 rebases 70 crawling-frames 594", which matches the round-3 Handoff.

Other checks, none of which turned up a defect:
- **Mode logic:** the first-person / third-person choice is the same in `extract` (lib.rs:373) and `step_player` (lib.rs:459). Both use `body_view`, and `ShadowOnly` always has fade 0.
- **Lantern placement:** the lantern's position comes from the camera that `walker.step` returns on the same tick, so it doesn't lag a tick behind.
- **Determinism:** `Carry` uses only glam quaternion rotation, which goes through `libm`, and the dump gains Lamp key 22.
- **No shadows on the viewmodel:** the viewmodel frame clears every light's shadow slot (`color[3] = -1`).
- **Docs:** the README line is limited to the new feature. `Cargo.lock` is unchanged.

FINDING R2-F1 NON-BLOCKING crates/oxel-render/src/renderer.rs:1520-1530 (`hold_pose` ancestor loop) and games/demo/src/lib.rs:345
  Basis: how the feature looks. The orchestrator note asks that "in third person her right hand stays on the lamp while the rest of her walks or runs".
  Problem: the hold pose puts every ancestor of the held arm at rest: `clavicle_r`, all the spine bones, `pelvis` and the root. The demo now draws the world body with `HOLD`, so in third person her pelvis and torso stay frozen at rest while her legs walk or run. The clip's hip bob and torso sway disappear from the whole body, not just from the arm. SPEC 5.15 documents this choice, so it isn't drift. Still, the run and sprint will look stiff, and the clip's pelvis height drop can leave her feet slightly off the floor.
  Fix: rest the ancestors only for the viewmodel arms, or only up to the clavicle for the world body. Then move the third-person lamp with the sampled hand, or accept the small sway.

FINDING R2-F2 NON-BLOCKING crates/oxel-render/src/renderer.rs (`LIGHT_GRID` snapping) and games/demo/src/lib.rs:366
  Basis: how the feature looks.
  Problem: light positions snap to a 1/16 m grid (SPEC 7.5), but the viewmodel lamp model is drawn exactly at `Carry::eye` in camera space. As she turns, the carried light's centre moves around inside or beside the lamp by up to about 3 cm. You can see this as its bands sliding across the glass and arms.
  Fix: none needed now. If it shows up in play, draw the lamp at the snapped light position, or exempt carried lights from snapping.

FINDING R2-F3 NON-BLOCKING docs/plan/wp/WP-0013-viewmodel-and-light.md (Handoff, first table)
  Basis: claims in the docs should match the latest measurement.
  Problem: the "after the fix" table still shows the round-2 numbers (7.2064 / 0.4605). The current run reads 7.2131 / 0.4617, which appears only in the last round-3 bullet. Both pass the gate.
  Fix: update the table to the round-3 numbers.

ORCHESTRATOR: none.

VERDICT: PASS

## Try it
```
make run ARGS=play
# Walk around in first person: her right arm holds a brass lantern in the lower right,
# its warm light pools on the floor and walls, and walls never cut through it.
# Press C (third person): her right arm holds the lantern out in front while she walks,
# her hand stays on it, and its light moves with her.
cargo test -p oxel-render --test viewmodel
```

## Handoff

**All criteria met.** Round 2 fixed the crawl gate as the re-evaluation directed: `Crawler::steady` (`crates/oxel-app/src/headless.rs`) now holds each light's position, as well as its colour and radius, at what that key first had. Moving lights are not dropped, `PointLight` is unchanged, and the doc comment and SPEC 5.10 (the `--crawl` line) say position is held. Only the measured snapshots change, so the simulation, its dumps, the goldens and `docs/demo.png` are as in round 1.

`make crawl-tour` after the fix, with the arms, lamp model and lit lantern as shipped (720 frames):

| run | crawl% | shimmer% | rebases | crawling |
|---|---|---|---|---|
| anchored | 7.2064 | 0.4605 | 70 | 594 |
| naive | 8.2091 | 0.4854 | 0 | 690 |

Anchored beats naive on both, and shimmer is under the 0.75% ceiling (SPEC 8.6). After the fix, `make lint` is clean and `make test` passes with no failures.

Round 1 measurements, before the crawler fix, for reference:

| run | crawl% | shimmer% | rebases |
|---|---|---|---|
| anchored, lantern lit (as shipped) | 8.7900 | 1.2539 | 70 |
| naive, lantern lit | 9.9910 | 1.2911 | 0 |
| anchored, lantern light off (arms and lamp model still drawn) | 7.2046 | 0.4604 | 70 |
| naive, lantern light off | 8.2073 | 0.4854 | 0 |
| before this WP (WP-0010): anchored / naive | 7.1531 / 8.1966 | 0.4553 / 0.4814 | |

In round 1 the excess came from the moving light: its toon bands and shadow edges slid across static surfaces as it followed the eye. The light-off run was a temporary edit to `LANTERN`, since reverted. With position held, the lit tour now measures almost exactly the light-off numbers.

Done and checked:
- Viewmodel pass with its own 60 degree vertical FOV, depth cleared, no shadows on the viewmodel; arm subset per body; hold pose (right arm, fingers, resting ancestors); `Carry` in `oxel-core` places the carried light in the simulation; the lantern model; the demo carries it from the start.
- `crates/oxel-render/tests/viewmodel.rs` covers four tests with goldens vm-rest, vm-walk, vm-wall, vm-close-wall, vm-turn-0 and vm-turn-1. I looked at each image. vm-rest and vm-walk are identical, and the test asserts that: the left arm swings out of view, and the hold pose keeps the lantern steady.
- Before blessing, `cargo test -p oxel-render --no-fail-fast` passed every existing render golden unchanged. `make golden` then changed only the new vm goldens, the demo tour PNGs, and `tour-720.ron`, whose dump gains the Lamp entity key 22 with its position.
- I looked at the tour goldens: first person shows the arm and lantern in the lower right, and third person shows the lantern at her right hand. `docs/demo.png` is frame 539 at 960x540, regenerated with `--display 960x540`.
- SPEC 7.7 (own FOV, depth only, no shadows, arms, carried light) and SPEC 5.15 (arm subset, hold pose) are updated. README has a viewmodel and carried-light feature line.
- `make lint` is clean.

Round 3 (review 1 and the orchestrator note):
- R1-F1: Try it now runs `make run ARGS=play` and names the C key.
- R1-F2: the `debug_mask` row is back to the approved "bit 1: viewmodel". The viewmodel pass now writes it: `GpuInstance.params.w` carries extra mask bits (`MASK_VIEWMODEL = 2` for viewmodel instances, 0 for the world), and world.wgsl ORs them into the mask. The 7.7 "Depth only" bullet now describes what the code does: it writes the mask (bit 1 set, bit 0 clear), and a viewmodel pixel replaces the world's even where a wall is nearer. `walls_never_clip_the_viewmodel` asserts that mask bit 1 marks exactly the viewmodel pixels, and that over the 0.3 m wall they read 2. The crawl metric reads only bit 0. `static_pipeline_is_unchanged` pins a hash of world.wgsl, so I re-pinned it with a note. Every existing render golden still passes unchanged.
- Orchestrator note / R1-F3: the demo's world body is drawn with `HOLD` too (`games/demo/src/lib.rs`), and `Carry::body` is now the held grip in the feet frame minus `LAMP_HANDLE`, (0.149, 1.37, -0.467). `hold_pose_grips_the_carried_lamp` now also asserts the third-person handle is within 2 cm of the held grip; it failed on the old (0.27, 0.8, -0.08). SPEC 7.7 and 5.15 say the world body holds with the same pose. The tour goldens, `tour-720.ron` and `docs/demo.png` are re-blessed. I looked at tour-539, 580, 600 and 640 (third person, walking): her right arm is held forward and the lamp hangs at her hand. I also looked at tour-120 (first person) and the 960x540 demo frame.
- R1-F4: `arms_and_lantern_at_rest_and_walking` also renders the arms unheld, placed so they hang in view, and asserts walking differs from rest.
- R1-F5: `hold_pose` logs a warning when sampling fails.
- Frame 539 (`docs/demo.png`): at tick 539 she faces +X (facing -1.68 rad) and the third-person camera faces -X (yaw 1.414 rad), so she faces the camera. The lamp on the image's left of her body is in her right hand: the dump has it 0.45 m ahead of her feet along her facing, and `hold_pose_grips_the_carried_lamp` pins it to `hand_r`'s grip.
- `make crawl-tour` rerun after the hold change: anchored 7.2131 crawl / 0.4617 shimmer (70 rebases, 594 crawling), naive 8.2165 / 0.4867 (0, 690). The gate still holds.
