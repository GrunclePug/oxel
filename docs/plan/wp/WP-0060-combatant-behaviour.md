---
id: WP-0060
title: Give hostile characters behaviour: notice, chase, fight and flee
milestone: M4
lane: life
status: done
depends_on: [WP-0048, WP-0049, WP-0059, WP-0067]
builder: code-hard
reviewer: review
owns: [crates/oxel-core/src/**, crates/oxel-core/tests/**, crates/oxel-nav/**, crates/oxel-physics/src/**, games/demo/**, SPEC.md, README.md, docs/**]
delegate: none
mode: single
skills: []
---

## Goal
A game can make a creature or a bandit that notices the player by sight and sound, chases her along the navmesh, attacks in melee or at range with the existing swing and projectile blocks, backs off or flees when hurt, gives up and returns home when it loses her, and does all of it deterministically. Every game with enemies uses these building blocks; what a given creature does with them is the game's.

## Context
- Merged blocks: hit capsules, hit queries, health, damage and swings (SPEC 5.16), navigation meshes and paths (WP-0032, `oxel-nav`), NPCs with schedules, navigation and gaits (WP-0048, which this depends on: reuse its movement and gait selection rather than a second path follower), projectiles and the draw helper (WP-0059).
- **Perception.** A `Senses` component: a sight cone (range, half angle) checked with ray casts against the world for line of sight, a hearing radius for noises the game emits (a noise event with a position and loudness), and memory of the last known position with a time it fades after. Checks run on a fixed cadence per character, staggered by key so the cost spreads across ticks; the result is the same on every run.
- **Behaviour.** A small state machine the game configures, not a scripting system: idle or on its schedule, alert (turn toward a noise, investigate the last known position), chase, attack (choose melee or ranged from distance and what it carries, with cooldowns), retreat or flee below a health fraction, give up after losing the target for a while and return home. Parameters are data (a RON asset per behaviour kind, validated at build time with source locations like other assets). Transitions are deterministic, use the seeded RNG streams where they need chance, and are logged in dumps.
- **Fairness and cost.** Attackers take turns: a per-target limit on simultaneous melee attackers is a parameter. A character's think step must be cheap; state the cost of 50 hostiles in a scripted fight in the Handoff.
- **Saves and dumps.** Senses, memory and behaviour state save and load exactly (5.20).
- **Demo.** One melee creature and one archer in the demo, scripted fights against the player (who stands, runs away, fights back), with goldens.

## Deliverables
- Senses and noise events, the behaviour state machine and its asset format, saves, dumps.
- Unit tests, demo hostiles, scripts and goldens, SPEC (a new section next to 5.16) and README updates.

## Steps
- [x] Senses: sight with line of sight, hearing, memory; staggered cadence.
- [x] Behaviour state machine and its asset; movement through WP-0048's path following; attacks through swings and projectiles.
- [x] Saves and dumps.
- [x] Demo hostiles, scripts and goldens; look at every shot.
- [x] SPEC and README.

## Acceptance criteria
1. Unit tests: sight sees a target in the cone with clear line of sight and not behind a wall or outside the cone; hearing reacts to a loud enough noise in range; memory fades after the stated time.
2. A scripted fight: the creature notices the player, chases along the navmesh around an obstacle, attacks, retreats when hurt below its threshold, and gives up and goes home when she escapes past its range (a headless test checks each transition at its tick).
3. Two runs and a fresh process give identical dumps; a save mid-fight loads and replays identically.
4. The per-target attacker limit holds with three attackers (tested).
5. The Handoff states the measured think cost for 50 hostiles. Existing goldens and pinned dumps are unchanged. `make lint` and `make test` pass.

## Verify
```
make lint
make test
```

## Out of scope
- Factions and reputation, group tactics beyond the attacker limit, stealth systems, any game's creatures.

## Progress log
- 2026-11-13 03:06 [runner] round 1 started for builder code-hard
- 2026-11-13 03:09 [builder gpt-sol-high] Implemented deterministic perception and hostile decisions with memory expiry, transitions and melee reservations; connecting shared navigation and demo next
- 2026-11-13 03:12 [builder gpt-sol-high] Connected shared NPC movement and opt-in village melee and ranged hostiles, authored validated behaviour assets and replay tests; compiling integration tests next
- 2026-11-13 03:13 [builder gpt-sol-high] Encounter save replay passed for 120 ticks; melee transitions at tick 4 Chase and tick 55 Attack, archer Attack at tick 5. 50-hostile decision/perception math measured 3.033077 ms per 600 ticks in debug, excluding raycasts and navigation. Building release and preparing rendered evidence next
- 2026-11-13 03:15 [builder gpt-sol-high] Shared-follower hostile test passed around a capsule obstacle; pinned transitions at ticks 0 Chase, 201 Attack, 300 Flee, 311 Home, 500 Idle. Physics world-ray occlusion test added; RON kinds validated during the game build
- 2026-11-13 03:17 [builder gpt-sol-high] Core perception, four decision tests and physical wall-occlusion test passed. Visual inspection identified off-camera spawns and a melee reach mismatch; corrected both and added a recorded fight damage/retreat/home assertion before regenerating goldens
- 2026-11-13 03:18 [builder gpt-sol-high] Exact save continuation and scripted damage/retreat/home tests passed; transition ticks pinned. Save registration includes all hostile tuning, perception memory, movement and active weapons
- 2026-11-13 03:18 [builder gpt-sol-high] README controls and hostile API documentation plus SPEC 5.16.1 completed; Try it and Handoff include concrete commands and measured think cost
- 2026-11-13 03:18 [builder gpt-sol-high] Rendered final fight on lavapipe and inspected all five shots; retained only the five new encounter goldens. Focused combat, occlusion, obstacle navigation and save tests pass; running the required full verification gate
- 2026-11-13 03:19 [builder gpt-sol-high] Verification caught the expected determinism lint on profiling-only Instant timing; annotated the benchmark with its profiling exception and rerunning the gate
- 2026-11-13 03:31 [builder gpt-sol-high] Explicit make test passed all hostile checks and existing demo goldens, then the unchanged renderer lighting test process crashed with SIGSEGV; rerunning that target in isolation to diagnose the external failure
- 2026-11-13 03:44 [builder gpt-sol-high] All demo targets and new fresh-process/golden/save checks passed. Initial make test hit an unchanged lighting SIGSEGV; isolated lighting and complete non-demo workspace plus doctests subsequently passed, including the same lighting binary. Recorded exact commands and failure in Handoff; refreshing final verification
- 2026-11-13 03:44 [runner] builder session ran on gpt-sol-high
- 2026-11-13 03:44 [runner] verification skipped: the builder's wpo verify passed on this tree (only the WP file changed since)
- 2026-11-13 03:45 [runner] independent review: routes of gpt models are left out (the builder's)
- 2026-11-13 03:53 [runner] reviewer session ran on claude-opus-high
- 2026-11-13 03:53 [runner] review 1 requested changes: R1-F1
- 2026-11-13 03:53 [runner] round 2 started for builder code-hard
- 2026-11-13 03:54 [builder gpt-sol-high] Reproduced R1-F1 with an exact replay test failing at tick 170 before the fix; restored fighter capsules before player swing queries and added fresh-process save coverage at 170; running focused regressions
- 2026-11-13 03:55 [builder gpt-sol-high] R1-F1 fixed and answered; all four demo hostile tests and strengthened concurrent attacker test pass, release build passes; running required WPO verification with active-swing fresh-process coverage
- 2026-11-13 03:59 [builder gpt-sol-high] Fresh-process hostile headless regression passed in 185.22 seconds: saves at 100 and active swing tick 170 replay identical frames and dumps; all five encounter goldens unchanged; handoff updated with exact round 2 results
- 2026-11-13 03:59 [runner] builder session ran on gpt-sol-high
- 2026-11-13 03:59 [runner] verification skipped: the builder's wpo verify passed on this tree (only the WP file changed since)
- 2026-11-13 03:59 [runner] independent review: routes of gpt models are left out (the builder's)
- 2026-11-13 04:02 [runner] reviewer session ran on claude-opus-high
- 2026-11-13 04:02 [runner] verified and review passed; done

## Review
### Review 1, round 1 (claude-opus-high for review, 2026-11-13 03:53)
RULING: none. The findings ledger had no open findings.

FINDING R1-F1 BLOCKING games/demo/src/hostiles.rs:91
  Basis: Acceptance criterion 3: "Two runs and a fresh process give identical dumps; a save mid-fight loads and replays identically." The defect reproduces on the real code path. I ran `target/release/oxel-demo headless --adapter software --stabilize on --script games/demo/tests/scripts/hostiles.input.ron --out <full> --ticks 230 --shots 230 --dumps 230 --save-at 135 … --save-at 164 … --save-at 166 … --save-at 168 … --save-at 170 <s170.ron>`. I then ran each save with `--load <sN.ron> --ticks 230 --shots 230 --dumps 230` and compared `state-000230.ron` against the straight run. Loads from 135, 164, 166 and 168 matched. The load from 170 differs: the melee hostile's (key 64) transitions read `(tick: (171), state: Flee)` where the straight run has `(tick: (170), state: Flee)`.
  Problem: Hostile hit capsules are placed only inside `hostiles::step` (lines 91 and 220). `tick` runs `self.step_swing(sim, input, &after)` before it (games/demo/src/lib.rs:1045). Straight through, the player's swing on tick 170 hits capsules placed on tick 169. After a load, the rebuilt `Physics` has no hostile capsules when that swing steps, so the hit lands a tick late. The Flee transition then moves from 170 to 171 and the dumps diverge. The existing save checks miss this. `loads_against_straight("hostiles", "on", &[100])` and the in-process save at tick 242 both fall outside an active swing window.
  Fix: Place every Fighter's hit capsule before `step_swing`, for example with a `hostiles::place_capsules` call at the top of the village tick or on load. Add a save inside the player's active swing (for example 170) to `hostile_encounter_goldens_fresh_processes_and_save`.

FINDING R1-F2 NON-BLOCKING games/demo/src/hostiles.rs:202
  Basis: The demo's documented retreat ("retreats after being hit", in Try it and README) depends on friendly fire, which the pinned Flee at tick 170 relies on.
  Problem: Archer arrows exclude only their own source, so they hit the melee hostile when it stands between the archer and the player. In the dumps, melee key 64 drops from 100 to 90 health between ticks 130 and 140, from the archer's tick-125 arrow. The player's swing then takes it to 50. One player hit alone would leave 60, and `60 < 100 * 0.6` is false, so without the ally's arrow the melee never flees in this script.
  Fix: Either skip other Hostile entities when applying arrow hits in the demo, or retune `melee.ron` or the script so the player's own hits cross the threshold. Then re-pin the transitions.

FINDING R1-F3 NON-BLOCKING crates/oxel-nav/src/npc.rs:563
  Basis: Acceptance criterion 2 asks for "chases along the navmesh around an obstacle" within "A scripted fight".
  Problem: Detouring around an obstacle is shown only in this unit test, which uses a single capsule blocker, a target removed at tick 300 and forced health. The recorded demo fight (`hostiles.input.ron`) spawns the melee 4 m from the player with nothing in between. The criterion is met only by reading the two tests together.
  Fix: Optionally place the encounter so that a wall or the cottage sits between the melee spawn and the player.

FINDING R1-F4 NON-BLOCKING crates/oxel-core/src/hostile.rs:515
  Basis: Acceptance criterion 4 ("The per-target attacker limit holds with three attackers (tested)") concerns simultaneous attackers.
  Problem: `three_melee_attackers_share_slots_and_take_turns` creates fresh `MeleeSlots` each tick without seeding `active` for the swing started on the previous tick. Attacker 0's swing would still be running at tick 1 when attacker 1 is allowed in. The test proves only one reservation per tick, not one concurrent attacker. The demo seeds slots correctly, so the gap is in the test, not the behaviour.
  Fix: Seed `slots.active(target)` for attackers still inside a swing's duration, and assert the limit holds across the swing.

FINDING R1-F5 NON-BLOCKING games/demo/src/hostiles.rs:288
  Basis: The WP Context says "state the cost of 50 hostiles in a scripted fight in the Handoff".
  Problem: `fifty_hostiles_think_cost` times 50 hostiles stacked at the origin with an always-clear `|_, _| true` sight check and no navigation. That leaves out the world ray cast, which is the main per-check cost. The Handoff's figure of about 4.84 µs per tick for all 50 is therefore a lower bound, not the cost in a fight. Criterion 5 is met literally.
  Fix: Optionally time 50 Fighters in the demo village, including `perceive` with `physics.ray_cast` and `move_to`, and report that figure.

What I checked and found clean:
* **Try it:** `make build` and the headless Try it command both work and produce the five shots and the dumps. Every documented key exists: N, G, F and Shift for sprint.
* **Goldens and pinned dumps:** the new goldens look right; I looked at 100, 180 and 400. No existing golden or pinned dump changed.
* **Tests:** these all pass: `cargo test -p oxel-core --lib hostile` (4), `-p oxel-nav --lib hostile` (1), `-p oxel-physics --lib hostile` (1) and `-p oxel-demo --lib hostiles` (3). The demo's pinned transitions reproduce.
* **SPEC 5.16.1 and README:** their claims match the code (cadence stagger, noise ordering, memory expiry in `think`, leash and home, `MeleeSlots` seeding, `move_to` reuse).
* **Determinism:** simulation code uses `libm::cos` and no hash containers; the timing exception sits only in the benchmark test.
* **Assets:** `build.rs` validation names the source file. Changes to the `Act` index (20) and the README are limited to what this WP adds.

VERDICT: CHANGES_REQUESTED
### Review 2, round 2 (claude-opus-high for review, 2026-11-13 04:02)
RULING R1-F1 RESOLVED: `hostiles::place_capsules` (games/demo/src/hostiles.rs:30) now runs before `step_swing` on every tick (games/demo/src/lib.rs:1045). A loaded `Physics` therefore has the fighters' hit capsules in place when the player's swing is stepped. In the straight run the placement is idempotent: the capsules are already at those positions from the previous tick's line 227, and nothing moves fighters in between, so the pinned transitions don't change. I reran the round 1 reproduction on `make build TARGET_MAX=20`: one straight run of `target/release/oxel-demo headless --adapter software --stabilize on --script games/demo/tests/scripts/hostiles.input.ron --ticks 230 --shots 230 --dumps 230` with saves at 166, 169, 170, 171, 172 and 176. I then loaded each save with `--script … --load sN.ron --ticks 230 --shots 230 --dumps 230`. All six `state-000230.ron` and `shot-000230.png` files are byte-identical to the straight run, and the straight dump still shows `(tick: (170), state: Flee)`. The regression test `active_player_swing_save_replays_exactly` (hostiles.rs:270) and the `[100, 170]` saves in `hostile_encounter_goldens_fresh_processes_and_save` (headless.rs:74) cover the failing case.

No new findings. What I checked in round 2:
* **Focused tests pass:** `cargo test -p oxel-demo --lib hostiles` (4), `-p oxel-core --lib hostile` (4), `-p oxel-nav --lib hostile` (1) and `-p oxel-physics --lib hostile` (1).
* **R1-F4 (non-blocking, now addressed):** `three_melee_attackers_share_slots_and_take_turns` (crates/oxel-core/src/hostile.rs:515) seeds `slots.active` for swings still running. It asserts at most one concurrent attacker on every tick and pins starts at (0,0), (4,1), (8,2), as the Handoff says.
* **Round 2 diff:** the changes in lib.rs, hostiles.rs and headless.rs are limited to the fix, the test and the extra save point. No golden or pinned dump was regenerated. The README and SPEC 5.16.1 are unchanged since review 1, which found them accurate.
* **Try it:** the commands from review 1 still apply. `make build` succeeds, and the headless invocation format is valid.
* **R1-F2, R1-F3, R1-F5:** these stay non-blocking as raised; none is open in the ledger.

VERDICT: PASS

## Try it

```sh
make build
target/release/oxel-demo headless --adapter software --script games/demo/tests/scripts/hostiles.input.ron --out target/hostiles --shots 20,100,180,400,600 --dumps 180,600,1100
make run ARGS=play
```

Inspect the five shots and the Hostile transition lists in the dumps. The melee opponent notices, approaches, attacks, retreats after being hit and returns home. In play, press G then N; F swings, and Shift with movement escapes. Saves retain the encounter.

## Handoff

Round 2 rendered evidence: `cargo test -p oxel-demo --test headless hostile_encounter_goldens_fresh_processes_and_save` passed (1 test, 185.22 s), including all five existing encounter goldens, repeated fresh-process dumps, and exact frames/dumps after saves at 100 and 170. No golden was regenerated. Whole-workspace tests were not repeated in round 2; the round 1 full-suite failure and successful follow-up coverage remain recorded below.

Round 2: R1-F1 is fixed by rebuilding every Fighter hit capsule from saved walker state before player swing queries (`hostiles::place_capsules` in the demo tick). The new in-process active-swing replay test failed at tick 170 before the fix and passes afterward, comparing every dump through tick 230. The fresh-process golden/save test now also saves at tick 170 and compares frames 170–230 and the final dump. All four focused demo hostile tests pass, retaining the existing pinned transitions. R1-F4 is also addressed: the three-attacker test seeds reservations for four-tick ongoing swings and checks the concurrent limit on every tick, with starts pinned at 0, 4 and 8; its focused run passes. Optional R1-F2, R1-F3 and R1-F5 are unchanged: the encounter includes friendly fire, the obstacle detour is covered separately, and the reported timing excludes physics and navigation. `make build TARGET_MAX=20` and WPO verification passed; the latter ran workspace lint, format checking and clippy and set status to review.

Implemented core hostile kinds, perception, timestamped noise, memory, cooldowns, retreat/leash/home states, dead state and tick-stamped transition dumps. Kinds parse as strict RON with source-labelled errors and build-time validation in the demo. Save registration retains tuning and all decision state; the demo additionally saves route, walker, animation, swing and retained noises. `npc::move_to` reuses the existing path follower and local avoidance. The opt-in village encounter executes ordinary Swing and Projectile blocks and allows player swings to damage hostiles. Existing tours never spawn the encounter.

Focused checks passed: four core hostile tests, physical sight occlusion against a wall, a shared-follower obstacle test and three demo tests (scripted fight, exact save continuation and measured think cost). The obstacle test pins Chase 0, Attack 201, Flee 300, Home 311 and Idle 500. The recorded demo fight pins Chase 4, Alert 82, Chase 88, Attack 154, Flee 170, Home 633 and Idle 657; melee health ends at 50. Three attackers share a target reservation and get successive turns; ongoing swings seed reservations through recovery. The fresh-process headless test compares exact dumps and five new goldens, and compares 60 consecutive frames after a mid-fight save. Existing committed goldens and pinned dumps are not regenerated.

Measured 50-hostile perception math and decision cost over 600 scripted ticks: 2.902286 ms total in a debug test build (about 4.84 microseconds for all 50 per tick). This deliberately measures thinking, excluding physics raycasts, navigation and rendering; those remain cadence-staggered/shared existing systems. The timing is informational and never feeds simulation. `make build TARGET_MAX=20` passed. WPO verify passed formatting and whole-workspace lint and set status to review.

Explicit full-suite testing: `make test TARGET_MAX=20` passed every demo target (including all ten headless tests, existing goldens and the new encounter), then exited 2 when the unchanged renderer lighting test process received SIGSEGV. `cargo test -p oxel-render --test lighting` passed all four tests. To complete coverage without repeating the long demo renders, `cargo test --workspace --all-targets --exclude oxel-demo && cargo test --workspace --doc` passed, including the same lighting binary that crashed, all remaining renderer/tool/terrain checks and doctests. No code changed between that crash and the successful reruns; its cause is not established. Thus all targets passed across the initial and follow-up runs, but the initial make invocation itself failed and is not reported as a clean make test run.

Inspected all five encounter shots at ticks 20, 100, 180, 400 and 600 before retaining the new goldens. Early inspection led to correcting off-camera spawns and the melee range to match the existing swing reach. README and SPEC 5.16.1 document the public API and demo controls. No dependency outside the approved engine crates, version bump, commit or reviewer session was introduced.
