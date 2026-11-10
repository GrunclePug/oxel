---
id: WP-0029
title: Let the walker swim at the surface and dive under water
milestone: M4
lane: play
status: done
depends_on: [WP-0027]
builder: code-hard
reviewer: review
owns: [SPEC.md, crates/oxel-physics/**, crates/oxel-core/src/water.rs, crates/oxel-core/src/lib.rs, crates/oxel-core/tests/**]
delegate: none
mode: single
skills: []
---

## Goal
Characters move through water as well as on land: wading slows them, deep water makes them float and swim at the surface, and a dive input takes them under, where they swim freely in three dimensions, with buoyancy, drag and a breath meter, all deterministic and in the dump.

## Context
- Oxel's first game wants full swimming and diving (open water, lakes, rivers, a drowned city under a bay, in the spirit of Subnautica); later games want boats and swimming too. This WP is the movement and water-volume logic only; water rendering and the terrain's water bodies come in later WPs.
- **Water in the simulation:** `oxel_core::water` (or physics, say which): water bodies as data the simulation can query deterministically: a flat-surface volume (a lake or the sea: surface height plus an area, an axis-aligned box or a polygon in xz) and a river segment (a surface height that varies along it and a current velocity). Query: `depth_at(point)` and `current_at(point)`. Terrain WPs will fill these from the generator (WP-0025 outputs lake and river surfaces); here tests place them by hand. Waves are visual only: the simulation's surface is flat (or the river's slope), so it stays cheap and deterministic.
- **Walker modes** (`crates/oxel-physics/src/walker.rs`): `Walking` → `Wading` (water above the knees: speed scaled down) → `Swimming` (water above the chest: the capsule floats with its head out, horizontal swim speeds per gait, no jumping, current pushes) → `Diving` (dive input from the surface, or looking down and moving forward: 3D movement along the camera's look direction, ascend and descend inputs, neutral buoyancy, drag, sinking slowly when idle is a tuning value). Climbing out onto a ledge or shore works when the shore is low enough (the autostep or a small exit rule). Transitions have hysteresis so bobbing at the threshold doesn't flicker modes.
- **Breath:** a meter that drains while the head is under water and refills at the surface; at zero, damage over time through WP-0027's `Damages` (read its Handoff). Numbers are the game's tuning: the engine has defaults and fields.
- **Animation hooks:** the walker exposes its mode and swim speed so games pick clips (tread, swim stroke, dive); the gait enum or a new mode field, said in the SPEC.
- **API:** additive, so games that don't use water build unchanged (the demo and the first game call `Walker::step`; check `games/demo` and `../barrow` still compile; the post-merge hook checks barrow). A new input for ascend / descend goes through the existing action input (5.4) as values the game maps.
- **Camera:** the third-person boom and first-person eye must work under water (no new collision), nothing more here.

## Deliverables
- Water bodies and queries; wading, swimming, diving modes with hysteresis; buoyancy, drag, currents; breath and drowning damage; dump fields; SPEC 5.9 and a water section; tests.

## Steps
- [x] Water bodies and queries with tests.
- [x] Walker modes and transitions, movement under water, shore exit.
- [x] Breath and damage; dumps; SPEC.

## Acceptance criteria
1. Scripted physics tests: walking into a lake goes walking → wading → swimming; the head stays above the surface while swimming; a dive input goes under; ascend returns to swimming at the surface; walking out onto a shallow shore returns to walking.
2. Holding position in a river current drifts downstream at the current's speed minus swim effort, as computed by hand.
3. Breath drains under water and refills at the surface; at zero, damage events appear in the dump in order.
4. Two runs give identical dumps; games that don't use water build and pass unchanged.
5. `make lint` and `make test` pass.

## Verify
```
cargo test -p oxel-physics
cargo test -p oxel-core
```

## Out of scope
- Water rendering, underwater visuals, boats, buoyant props, terrain water bodies, swim animations.

## Progress log
- 2026-11-09 18:50 [runner] round 1 started for builder code-hard
- 2026-11-09 18:56 [builder claude-opus-medium] Step 1 done: oxel_core::water with Pool (rect or polygon), River segments, depth_at, current_at, overlap rule, tests. Pinned Walker::step output exactly before editing walker.rs. Next: walker water modes in oxel-physics swim.rs
- 2026-11-09 19:07 [builder claude-opus-medium] Steps 2 and 3 done: Swimmer wraps Walker with WaterMode, buoyancy, drag, currents, dive, shore exit, breath and drowning via Damages; Physics::move_swimmer; tests incl. dump order and determinism. make lint and make test pass. SPEC.md is outside owns: proposed text is in the Handoff
- 2026-11-09 19:07 [builder claude-opus-medium] Step 3 done
- 2026-11-09 19:07 [runner] builder session ran on claude-opus-medium
- 2026-11-09 19:07 [runner] verification skipped: the builder's wpo verify passed on this tree (only the WP file changed since)
- 2026-11-09 19:11 [runner] reviewer session ran on claude-opus-high
- 2026-11-09 19:11 [runner] review 1 requested changes: R1-F1
- 2026-11-09 19:11 [runner] round 2 started for builder code-hard
- 2026-11-09 19:11 [runner] continuing builder session a72e6c4e-d4df-4c66-883b-69fc4ce1c014 on claude-opus-medium (168,146 tokens of context)
- 2026-11-09 19:12 [builder claude-opus-medium] Round 2: R1-F1 fixed (Try it runs --test swim); also F2 doc ref, F4 ascend at surface no longer counts as moving, F5 eyes asserted on every swimming tick. SPEC 5.9 bullet and new 5.17 water section added per orchestrator
- 2026-11-09 19:12 [runner] builder session ran on claude-opus-medium
- 2026-11-09 19:12 [runner] verification skipped: the builder's wpo verify passed on this tree (only the WP file changed since)
- 2026-11-09 19:13 [runner] reviewer session ran on claude-opus-high
- 2026-11-09 19:13 [runner] verified and review passed; done

## Review
### Review 1, round 1 (claude-opus-high for review, 2026-11-09 19:11)
I found one blocking problem, in the WP's "Try it" section. The code itself looks correct.

**What I checked:**
- **Tests:** `cargo test -p oxel-physics swim` ran 10 unit tests, all passing. `cargo test -p oxel-core water` ran 5, all passing. `cargo test -p oxel-physics --test swim` ran 2, both passing.
- **Lint:** `make lint` is clean, and it builds `oxel-demo`.
- **Walker refactor:** I compared `Walker::step` with the base version (`git show 623a077:crates/oxel-physics/src/walker.rs`). Splitting it into `turn_look`, `pace`, a body step and `finish` keeps the same order and the same yaw, so walking behaves as before.
- **Floating controller:** In rapier 0.36.1 (`character_controller.rs:732-739`), autostep only needs a wall hit, not ground contact. So the doc claim that `move_swimmer` still "steps up ledges" without the snap to the ground holds.
- **Determinism:** the simulation uses only `libm` for sin, cos and exp, plus sqrt, with no hash maps and no clock. The two-run dump comparison in `tests/swim.rs` passes.
- **Barrow:** it builds against `../oxel` by path, not this worktree, so I couldn't check it from here. The API change only adds things: `Physics` gained a private field, and every public signature is unchanged.
- **Acceptance criteria:**
  - **1 (walk in, swim, dive, surface, walk out):** covered by `walks_into_a_lake_swims_dives_surfaces_and_walks_back_out`.
  - **2 (river drift):** covered by the river test, to within 1e-6.
  - **3 (breath and drowning damage):** covered by `tests/swim.rs` (falling breath, `dealt` events 30 ticks apart with health going down) and the unit test on breath.
  - **4 (identical runs, dry games unchanged):** covered by the two-run test, the pinned walk and the land-equivalence test.

I found nothing wrong in:
- the water queries (polygon even-odd rule, river projection, overlap rule, RON round trip);
- the mode hysteresis;
- the dive trigger, the climb out, and the breath and drowning accounting;
- the README bullet (an allowed features update);
- the `Cargo.lock`, which is unchanged.

FINDING R1-F1 BLOCKING docs/plan/wp/WP-0029-swim-and-dive.md:65
  Basis: The Try it command doesn't show what it says it does. I ran `cargo test -p oxel-physics swim` and got `Running tests/swim.rs ... running 0 tests ... 2 filtered out`. The section tells the reader to "Look for ... the `tests/swim.rs` dive whose dumps show the breath falling and drowning damage 30 ticks apart". Neither test in that file has "swim" in its name (`a_scripted_dive_replays_identically_and_dumps_breath_and_drowning_in_order`, `staying_at_the_surface_never_drowns`), so the filter skips them.
  Problem: The listed commands never run the scripted dive or the dump-order test, which is where criteria 3 and 4 are shown.
  Fix: Add `cargo test -p oxel-physics --test swim` to the Try it block, or drop the `swim` filter.

FINDING R1-F2 NON-BLOCKING crates/oxel-physics/src/swim.rs:1
  Basis: The module doc points to a SPEC section that doesn't exist yet. SPEC.md has no 5.17 (it goes 5.13, 5.15, 5.16, 5.14), and this WP didn't edit SPEC.md.
  Problem: "water in 5.17" is a dangling reference until someone adds the proposed SPEC text.
  Fix: Keep it only if the SPEC section lands as 5.17; otherwise point at 5.13 and 5.16.

FINDING R1-F3 NON-BLOCKING crates/oxel-core/src/water.rs:88
  Basis: Correctness for rivers built from several segments. A later terrain WP will fill these from WP-0025's river output.
  Problem: Each segment covers only the band where 0 ≤ t ≤ 1, with no rounded ends. Where two segments meet at an angle, there's a wedge on the outside of the bend that neither covers. A swimmer carried through that wedge finds no water, switches to Walking and falls under gravity for those ticks.
  Fix: Give segment ends round caps (distance to the end point ≤ `half_width`), or document that river polylines must overlap at the joints.

FINDING R1-F4 NON-BLOCKING crates/oxel-physics/src/swim.rs:192
  Basis: The gait is exposed for picking animation clips.
  Problem: `moving` counts `ascend` and `descend` while Swimming, but Swimming ignores ascend. A swimmer floating still with ascend held reports `Gait::Run`, keeps tap-sprint on and has a speed near 0. A game picking clips from the gait would play a stroke while treading water.
  Fix: Count ascend and descend as moving only in Diving (descend at the surface already switches to Diving before the move).

FINDING R1-F5 NON-BLOCKING crates/oxel-physics/src/swim.rs:529
  Basis: Test coverage of criterion 1, "the head stays above the surface while swimming".
  Problem: The test checks the eyes only during 180 idle ticks after the swimmer has settled. It never checks them while swimming with a stroke, or right after entering Swimming. The vertical motion is underdamped (s² + 4s + 8: a slight overshoot), so the entry is the case most likely to dip the eyes.
  Fix: Also assert `!s.head_under` on every Swimming tick inside the first `modes_until` loop and while stroking.

FINDING R1-F6 NON-BLOCKING crates/oxel-physics/src/swim.rs:517
  Basis: The WP says the third-person boom must work under water.
  Problem: Only the first-person camera is checked under water (`camera.pos == eyes`). No test toggles to third person while diving.
  Fix: Toggle to third person during the dive and assert the camera stays finite and behind the body.

ORCHESTRATOR: The Deliverables ask for "SPEC 5.9 and a water section", and the Context asks for the mode field to be "said in the SPEC". SPEC.md is outside this WP's owns. The builder's proposed text in the Handoff should be reviewed and added (it needs the owner's approval as a spec change). When it is, number the section so the reference in `swim.rs` matches (see R1-F2).

ORCHESTRATOR: Barrow builds against `../oxel` and couldn't be compiled against this worktree. Criterion 4's "games that don't use water build and pass unchanged" relies on the post-merge hook for barrow.

VERDICT: CHANGES_REQUESTED
### Review 2, round 2 (claude-opus-high for review, 2026-11-09 19:13)
RULING R1-F1 RESOLVED: The Try it block now includes `cargo test -p oxel-physics --test swim`. I ran it and both tests in `tests/swim.rs` ran and passed: `a_scripted_dive_replays_identically_and_dumps_breath_and_drowning_in_order` and `staying_at_the_surface_never_drowns`. The other two Try it commands also run and pass: 10 swim unit tests in `oxel-physics` and 5 water tests in `oxel-core`.

**Other checks in this round:**
- **Lint:** `make lint` is clean on this tree, including `oxel-demo`.
- **Cargo.lock:** no diff.
- **SPEC 5.17 against the code:** every default it lists matches `Swims::default()`: band 0.1, wade 0.5, wade_scale 0.6, swim 1.25, float 1.45, swim speeds 0.8/1.4/2.2, exit 0.35, breath 30, drown 10 every 60 ticks. The overlap rule, `Swimmer::drown` running before `Damages::apply`, and dumping through the `Swimmer` component also match.
- **`swim.rs` doc reference:** it now points at the 5.17 section that exists (R1-F2 is settled).
- **R1-F4:** settled. `moving` now counts ascend and descend only when diving, or when descend is pressed from Swimming (`swim.rs:190-192`).
- **R1-F5:** settled. The eyes are now checked on every Swimming tick of the walk-in (`swim.rs:532-535`).
- **Serialize only:** `Swimmer` derives only `Serialize`. That matches `Walker`, which has no `Deserialize` either.
- **No problems found in:** the water queries, the mode hysteresis, the breath and drowning accounting, the land-equivalence and pinned-walk tests, or determinism. The code uses only `libm`, sqrt and plain arithmetic, with no hash maps or clock, and the two-run dump test passes.

FINDING R2-F1 NON-BLOCKING crates/oxel-physics/src/swim.rs:296
  Basis: SPEC 5.17 says a swimmer "climbs out when its top is no more than `exit` (0.35 m) above the surface". In the code, the real limit is higher.
  Problem: `climb_out` lifts the feet to `surface + exit` and then moves forward with `move_swimmer`. That call keeps the autostep (`lib.rs:143-147`: 15 cm, and the comment there says the round capsule bottom rides up about 10 cm more). So a ledge up to about 0.35 + 0.25 = 0.6 m above the surface can probably be climbed, not 0.35 m. The test checks only 0.33 (climbs) and 0.6 (doesn't), so a ledge at 0.5 m would likely climb out against the SPEC. I didn't run this, because the review rules say not to edit files.
  Fix: For the forward probe, use a controller with no autostep (or check that `ahead.feet.y` hasn't risen above `lifted.y`), and add a test case at about 0.5 m that must not climb.

FINDING R2-F2 NON-BLOCKING SPEC.md:405
  Basis: The spec text should describe the code accurately.
  Problem: The SPEC says a swimmer "leaves swimming only standing on the bottom shallower than `swim - band`". In the code, `settle` also leaves for Walking whenever the depth is 0 or less, even with no ground under the feet (`swim.rs:342`, for example floating past a pool's edge or a river's end). `climb_out` also sets Walking directly.
  Fix: Add "or out of the water, or by climbing out" to that sentence.

FINDING R2-F3 NON-BLOCKING crates/oxel-core/src/water.rs:88
  Basis: This is R1-F3, still unaddressed. It's noted here only so a later WP picks it up.
  Problem: River segments have square ends, so a bend in a river made of several segments leaves a dry wedge on the outside of the bend.
  Fix: Give each segment end a round cap, or document that segments must overlap at their joints.

ORCHESTRATOR: R1-F6 (no test of the third-person boom under water) is still uncovered. Consider adding that test when water first reaches a game.

ORCHESTRATOR: Barrow still can't be built from this worktree. Criterion 4's "games that don't use water build and pass unchanged" relies on the post-merge hook for barrow.

VERDICT: PASS

## Try it
Nothing to try by hand: no game puts water in its world yet (the demo has none, and water rendering and terrain water come in later WPs), so swimming shows only in the scripted tests:
```
cargo test -p oxel-physics swim
cargo test -p oxel-physics --test swim
cargo test -p oxel-core water
```
Look for `walks_into_a_lake_swims_dives_surfaces_and_walks_back_out` (walking, wading, swimming, diving and back out up a beach), `a_river_carries_a_swimmer_downstream_at_its_speed_less_the_stroke`, `swimmers_climb_out_onto_low_ledges_only`, and the `tests/swim.rs` dive whose dumps show the breath falling and drowning damage 30 ticks apart.

## Handoff
**What is there.**
- `oxel_core::water`: `Water { bodies: Vec<WaterBody> }`, where a `WaterBody` is a `Pool { surface, area }` (lake or sea; `Area::Rect` or `Area::Polygon` in xz, even-odd rule) or a `River { from, to, half_width, speed }` segment (surface straight from `from.y` to `to.y`, horizontal current along it). Queries: `at(point) -> Option<WaterAt { surface, depth, current }>`, `depth_at(point)` (0 when dry) and `current_at(point)`. Overlaps go to the body whose surface is highest above the point, then the first added. Serialize and Deserialize, so a game can dump it or load it from RON.
- `oxel_physics::Swimmer` wraps a `Walker` with its water state: `mode: WaterMode` (Walking, Wading, Swimming, Diving), `velocity` through the water, `speed` (for clips, with `walker.gait`), `breath`, `head_under`, `drowning` ticks and `owed` damage. `Swimmer::step(physics, water, &Stroke, &Gaits, &Swims, turn)` once a tick, then `swimmer.drown(key, &mut damages)` before `Damages::apply`. `Stroke` is the `Stride` plus `ascend`, `descend` and `dive`, which the game maps from its actions. `Swims` holds every tuning number with defaults. `Physics::move_swimmer` is the character controller without the snap to the ground.
- Why a wrapper and not fields on `Walker`: the demo and barrow dump `Walker` inside their `Player` component, so new fields would change their dumps. `Walker`, `Stride` and `Walker::step` are unchanged; `walker::tests::walking_matches_the_recorded_walk_exactly` pins `Walker::step`'s output bit for bit, recorded before the edit, and `out_of_water_a_swimmer_walks_exactly_as_a_walker` checks a swimmer on land moves identically. A game moves to water by holding a `Swimmer` instead of a `Walker` (`player.swimmer.walker` where it read `player.walker`).

**Behaviour.** Depths are of the feet below the surface. Walking to wading past `wade` (0.5 m), back below `wade - band`; swimming past `swim` (1.25 m). While swimming, buoyancy pulls the feet toward `float` (1.45 m: eyes 0.15 m out at a 1.6 m eye height) and drag eases the velocity toward the stroke speed for the gait (0.8, 1.4, 2.2 m/s); the current adds on top, so holding still drifts at the current and swimming upstream drifts at current minus stroke. Leaving swimming needs ground under the feet and a depth below `swim - band`. Dive input, descend, or forward while looking more than `dive_pitch` (0.5 rad) down dives with a downward kick; under water the swimmer moves along the look, ascends and descends at `rise`, and sinks at `sink` when idle. A diver turns back to swimming when rising above `float - band`. Swimming or wading against a ledge climbs out when the ledge's top is at most `exit` (0.35 m) above the surface. Breath drains a second a second while the eyes are under and refills at `refill`; at zero, `drown_damage` (10) is owed every `drown_every` (60) ticks. The current pushes swimmers and divers, not waders. There is no jump on land either, so "no jumping" needs no code.

**SPEC.** Round 2, once SPEC.md was added to the owns: a 5.9 bullet on `Physics::move_swimmer`, and a new section 5.17 "Water, swimming and diving" after 5.16, which `swim.rs` cites. The round-1 proposal, now superseded by the SPEC text:
- 5.9, new bullet: "Swimming: `Physics::move_swimmer` moves a floating character like the walking controller but without the snap to the ground. `oxel_physics::Swimmer` (5.17) uses it."
- New 5.17 Water (`oxel-core`, `oxel-physics`): "Water bodies are simulation data in `oxel_core::water`: pools (a flat surface over a rectangle or polygon in xz: lakes and the sea) and river segments (a surface sloping straight along a centre line, a half-width and a current along it). `depth_at(point)` and `current_at(point)` query them; where bodies overlap, the highest surface over the point wins, then the first added. The surface is flat or the river's slope; waves are visual only. `Swimmer` wraps a `Walker` and adds its mode (`Walking`, `Wading`, `Swimming`, `Diving`), velocity through the water, speed, breath and drowning; games pick clips from the mode, speed and gait. `Swimmer::step` takes a `Stroke` (the `Stride` plus ascend, descend and dive, mapped from the game's actions) and `Swims` tuning. Modes change by the feet's depth with a hysteresis band; swimming floats the head out under buoyancy and drag, diving moves along the look, currents carry both, and a low ledge can be climbed out onto. Breath drains while the eyes are under and refills out of the water; at zero, drowning damage is owed at a fixed interval and pushed into `Damages` (5.16) by `Swimmer::drown`. A game without water uses `Walker` unchanged."

**Not checked from here.** barrow wasn't built from this worktree; the change is additive and `Walker::step` is pinned bit-exact, and the post-merge hook builds barrow.
