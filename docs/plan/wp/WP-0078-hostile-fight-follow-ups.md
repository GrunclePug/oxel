---
id: WP-0078
title: Make the demo fight's retreat, detour and cost stand on their own
milestone: M4
lane: life
status: done
depends_on: [WP-0060]
builder: code
reviewer: review
owns: [games/demo/**, crates/oxel-nav/tests/**, README.md, docs/**]
delegate: none
mode: single
skills: []
---

## Goal
The demo's scripted fight shows each hostile behaviour from WP-0060 directly: the melee hostile retreats because of the player's own hits, chases around a real obstacle, and the Handoff states what 50 hostiles cost in an actual fight.

## Context
- Follows WP-0060 (hostile characters notice, chase, fight and flee), whose second review passed with three non-blocking findings. Read its merged code, Try it and Handoff first.
- **R1-F2, retreat by friendly fire (`games/demo/src/hostiles.rs:202`).** Archer arrows exclude only their own source, so they hit the melee hostile when it stands between the archer and the player. In the dumps, melee key 64 drops from 100 to 90 health between ticks 130 and 140 from the archer's tick-125 arrow; the player's swing takes it to 50. One player hit alone leaves 60, and `60 < 100 * 0.6` is false, so without the ally's arrow the melee never flees in this script, although Try it and the README say it retreats after being hit. Either skip other `Hostile` entities when applying arrow hits in the demo, or retune `melee.ron` or the script so the player's own hits cross the threshold; then re-pin the transitions.
- **R1-F3, no obstacle in the fight (`crates/oxel-nav/src/npc.rs:563`).** Chasing around an obstacle is shown only in a unit test with one capsule blocker; the recorded fight (`hostiles.input.ron`) spawns the melee 4 m from the player with nothing between them. Place the encounter so a wall or the cottage sits between the melee spawn and the player, so the recorded fight shows the detour.
- **R1-F5, the 50-hostile cost is a lower bound (`games/demo/src/hostiles.rs:288`).** `fifty_hostiles_think_cost` times 50 hostiles stacked at the origin with an always-clear sight check and no navigation, so it leaves out the world ray cast, the main per-check cost. Time 50 fighters in the demo village including `perceive` with `physics.ray_cast` and `move_to`, and report that figure (and the machine load while measuring) in the Handoff.

## Deliverables
- The fight retreats on the player's hits and detours around an obstacle, with re-pinned dumps and goldens; a realistic 50-hostile cost measurement; README and Try it updated if what they describe changes.

## Steps
- [x] Retreat from the player's own hits; re-pin.
- [x] Encounter placed behind an obstacle; re-pin.
- [x] Realistic 50-hostile timing; Handoff.

## Acceptance criteria
1. In the recorded fight, the melee hostile flees after the player's hits alone (no ally arrow lands on it, shown in the dumps), and the transitions are pinned.
2. The recorded fight shows the melee chasing around a wall or building on the navmesh (dump positions show the detour).
3. The Handoff states the per-tick cost of 50 fighters in the village with ray-cast perception and navigation, how it was measured, and the load at the time.
4. Save and load mid-fight still continue bit for bit; goldens and dumps outside the fight are unchanged. `make lint` and `make test` pass.

## Verify
```
cargo test -p oxel-demo hostile
make lint
make test
```

## Out of scope
- New hostile behaviours, factions or weapons; engine changes beyond what a finding needs.

## Progress log
- 2026-11-13 10:03 [runner] round 1 started for builder code
- 2026-11-13 10:07 [builder gpt-sol-medium] Implemented allied arrow damage filtering, retreat threshold and cottage detour; route and health pins added; regenerating encounter goldens and validating save continuation
- 2026-11-13 10:08 [builder gpt-sol-medium] Pinned cottage detour positions, health and transitions; measured real 50-fighter village cost and documented reproduction
- 2026-11-13 10:08 [builder gpt-sol-medium] Realistic timing and Handoff completed; running required verification
- 2026-11-13 10:10 [builder gpt-sol-medium] Inspected all five regenerated encounter shots: hidden spawn, corner detour, close melee and retreat; release build passed; fresh-process replay and full verification still running
- 2026-11-13 10:14 [builder gpt-sol-medium] Verification passed focused hostile tests but clippy rejected test module placement; moved module to end of file and rerunning verification
- 2026-11-13 10:20 [builder gpt-sol-medium] WPO verification passed and set review; running explicit make test because verification output did not include it
- 2026-11-13 10:39 [builder gpt-sol-medium] WPO verify passed and status is review; explicit make test passed all workspace targets and doctests; release build passed; final evidence recorded
- 2026-11-13 10:39 [runner] builder session ran on gpt-sol-medium
- 2026-11-13 10:39 [runner] verification skipped: the builder's wpo verify passed on this tree (only the WP file changed since)
- 2026-11-13 10:39 [runner] independent review: routes of gpt models are left out (the builder's)
- 2026-11-13 10:45 [runner] reviewer session ran on claude-opus-high
- 2026-11-13 10:45 [runner] review 1 requested changes: R1-F1
- 2026-11-13 10:45 [runner] round 2 started for builder code
- 2026-11-13 10:47 [builder gpt-sol-medium] Fixed R1-F1 with engagement and attack assertions; all 50 engage and three attack. Debug 2.800 ms per tick; release 0.500 ms per tick. Corrected README and script ordering; running verification.
- 2026-11-13 11:08 [builder gpt-sol-medium] Round 2 complete: WPO verify passed and set review. Explicit make test passed every workspace target and doctest, including all ten headless tests in 251.17 seconds, unchanged non-encounter goldens and pixel stability. Debug and release timing passed with all 50 engaged and three attackers. Initial timing compilation failed on unavailable direct libm import; corrected to test-only atan2 and all subsequent checks passed. No commit or version change.
- 2026-11-13 11:09 [runner] builder session ran on gpt-sol-medium
- 2026-11-13 11:09 [runner] verification skipped: the builder's wpo verify passed on this tree (only the WP file changed since)
- 2026-11-13 11:09 [runner] independent review: routes of gpt models are left out (the builder's)
- 2026-11-13 11:11 [runner] reviewer session ran on claude-opus-high
- 2026-11-13 11:11 [runner] verified and review passed; done

## Review
### Review 1, round 1 (claude-opus-high for review, 2026-11-13 10:45)
RULINGS: the ledger has no open findings.

FINDING R1-F1 BLOCKING docs/plan/wp/WP-0078-hostile-fight-follow-ups.md:113 (test at games/demo/src/hostiles.rs:316-376)
  Basis: Acceptance criterion 3, "The Handoff states the per-tick cost of 50 fighters in the village with ray-cast perception and navigation, how it was measured, and the load at the time." I reproduced the defect on the real code path: a copy of the workspace in the scratchpad (the repository was not edited), with only a print of each fighter's `Hostile` state and transitions added after the existing final assert of `fifty_hostiles_think_cost`. The command was `cargo test --manifest-path <copy>/Cargo.toml -p oxel-demo --lib fifty_hostiles_think_cost -- --nocapture`. It printed `never left Idle: 29 of 50`. The other 21 each have exactly one transition, `Chase`, and none ever reached `Attack`.
  Problem: Each fighter is spawned with `Walker::new(crate::BODY, home, 0.0, ...)`, so it faces -Z. The player stands at (2078, 32), so the three rows at z = 28, 30 and 32 have the player behind them or beside them. The test also makes no noise, because every input frame is `frame(&[])`. `perceive` checks the view angle before it calls the ray-cast closure, so those 29 fighters never ray cast and never navigate. The 21 that chase pile up about 1–2 m from the player under local avoidance and never get within the 0.95 m melee range. That means no melee runs at all, even though the test restores the player's health every tick "to keep combat active". The Handoff says the 5.964 ms per tick "includes ray-cast perception, decision making, complete navigation, local avoidance, capsule updates and melee execution" for 50 fighters. In fact it covers 21 chasers, 29 idle fighters and no melee, so it is still a lower bound, which is the R1-F5 problem WP-0078 was opened to fix.
  Fix: Make all 50 fighters engage, either by facing each one toward the player or by adding a noise input (`Swing`) on the first frame. Spread them out so several reach melee range. Assert that every fighter left `Idle` and that at least one reached `Attack`, then re-measure and correct the Handoff text.

FINDING R1-F2 NON-BLOCKING docs/plan/wp/WP-0078-hostile-fight-follow-ups.md:113
  Basis: Why it matters: the figure is used to judge whether 50 hostiles are affordable. It was taken from a debug test build at a load average of 43. My instrumented run of the same test measured 1.70 s at a load average of 8.6, against the Handoff's 3.58 s, so most of the number is load noise.
  Problem: A debug build under heavy load gives a per-tick cost that says little about the release game.
  Fix: When re-measuring for R1-F1, also run `cargo test --release -p oxel-demo --lib fifty_hostiles_think_cost -- --nocapture` and report that figure, preferably at low load.

FINDING R1-F3 NON-BLOCKING README.md:105
  Basis: Why it matters: the README states as fact where the melee opponent starts. In the code (`games/demo/src/hostiles.rs:47`) the spawn is the player's feet plus (-6, 0, -10), wherever the player is when `N` is pressed.
  Problem: "The melee opponent starts behind the cottage west wall" is true only if `N` is pressed at the village spawn point (2078, 32). Pressed anywhere else in the village, the opponent appears 6 m left and 10 m ahead of wherever the player stands.
  Fix: Say "when summoned from the village spawn point", or anchor the melee home to a fixed village point.

FINDING R1-F4 NON-BLOCKING games/demo/tests/scripts/hostiles.input.ron:8-9
  Basis: Why it matters: the script is meant to be easy to read and diff.
  Problem: The segment that starts at 280 comes before the one that starts at 270. It compiles and plays correctly, but the order misleads the reader.
  Fix: Put the `from: 270` look segment before the `from: 280` swing.

What I checked and found sound:
- **Retreat on the player's hit alone (criterion 1):** I ran the Try it headless command with a dump every 10 ticks. Every archer arrow (around ticks 15, 135, 255 and 375) lands on the player, whose health goes 90, 80, 70, 60. The melee fighter stays at 100 until the player's swing lands between dumps 290 and 300, then stays at 60. Flee starts at 290, as pinned.
- **Arrow filter:** `apply_arrow_damage` keeps push order, so its sequence numbers, sort order and `dealt`/`died` events are the same as before for every hit that isn't hostile on hostile. Arrows the player fires and dummy hits behave as before.
- **Detour around the cottage (criterion 2):** at tick 142 the melee fighter's navmesh path is `[(2072.71, 25.43), (2073.0, 26.8), (2078, 32)]`, which turns at the cottage's south-west corner (the cottage spans x 2074–2082, z 20–26). Dumps 150 and 200 put it west of the wall, then south of it. The detour is shallow but real.
- **Goldens:** 200 shows the fighter coming round the corner, 300 shows it close, and 400 shows it gone after the turn back. Only the hostile goldens changed.
- **Saves and tests:** the save points at 290 and the `active_player_swing` window line up with the swing pressed at 280 that lands at 290. The headless test only compares dumps between two fresh processes.
- **Try it:** both commands exist and run. `make build` passed, the headless run passed, and the timing test passes.
- No determinism problems: there are no hash maps and no wall-clock time in simulation code. The `Instant` and `/proc/loadavg` reads are in the test only, under an `#[expect]` with a reason.

ORCHESTRATOR: My instrumented copy built into `target/review-copy` (1.8 GB). I deleted it, and `git status` shows the same 14 entries as before.

VERDICT: CHANGES_REQUESTED
### Review 2, round 2 (claude-opus-high for review, 2026-11-13 11:11)
RULING R1-F1 RESOLVED: `fifty_hostiles_think_cost` (`games/demo/src/hostiles.rs:316-392`) now points every fighter at the player using `atan2(-dx, -dz)`, which matches `forward = rot_y(facing) * -Z`. It places fighter 0 0.7 m from the player and asserts that every fighter leaves Idle and at least one reaches Attack. I checked this on a copy of the workspace in the scratchpad, adding only prints after the final assert. 48 of the 50 entered Chase. The other 2, at 0.7 m and 0.8 m, went straight to Attack. Three reached Attack in all. So the timed loop now covers ray-cast perception, navigation, avoidance and melee for all 50. Measured here:
- Debug: 1.698 s per 600 ticks (Handoff: 1.680 s), at load 1.13.
- Release: 297.95 ms (Handoff: 300.26 ms), at load 12.26.

The Handoff's figures, method and load reporting meet criterion 3. The earlier non-blocking findings are addressed too: R1-F2 (release figure reported), R1-F3 (README now says "When summoned from the village spawn point") and R1-F4 (the script segments are in order).

FINDING R2-F1 NON-BLOCKING games/demo/src/hostiles.rs:328
  Basis: Why it matters: the Handoff says "three reaching Attack" as if all three were still fighting the player. That makes the timed scene look tidier than it is.
  Problem: In my instrumented run, fighter 0 (0.7 m from the player, never moved from home) ended in Flee after 2 transitions. The test restores the player's health every tick and the player never swings. So its health can only have dropped from other hostiles' melee swings: melee friendly fire. The figure is still valid, since it now includes ally hits. The recorded fight has only one melee hostile, so criterion 1 is not affected.
  Fix: Optionally mention in the Handoff that hostile melee swings can still hit allies (only arrows are filtered), or leave that for a later WP.

What I checked and found sound:
- **Focused hostile tests:** `cargo test -p oxel-demo --lib hostile` ran 5 tests and all passed. The scripted melee transitions are Alert 82, Chase 142, Attack 284, Flee 290, Home 802, with health 60 at the end, matching the pins and the Handoff.
- **README:** the change is limited to what the WP changes (where the melee spawns, retreat after one player hit, arrows sparing allies), and every claim matches the code.
- **Try it:** the commands exist. The debug and release timing commands both ran and print elapsed time and load.
- **Determinism:** `atan2`, `Instant` and `/proc/loadavg` appear only in the timing test, under its existing `#[expect(clippy::disallowed_methods)]`. Simulation code is unchanged apart from the arrow filter.
- **Scratchpad copy:** I removed it afterwards, and `git status` shows the same 14 entries as before.

VERDICT: PASS

## Try it

```sh
make build
target/release/oxel-demo headless --adapter software --script games/demo/tests/scripts/hostiles.input.ron --out target/hostiles --shots 20,200,300,400,600 --dumps 150,200,300,1100
cargo test -p oxel-demo --lib fifty_hostiles_think_cost -- --nocapture
cargo test --release -p oxel-demo --lib fifty_hostiles_think_cost -- --nocapture
```

The melee fighter starts west of the cottage, hears the first swing, rounds the southwest corner (dumps 150 and 200), attacks, and retreats after the player turns left and hits it. Health stays at 100 until tick 290, then stays at 60. The final dump records its return home. The timing test prints the elapsed time and Linux load averages.

## Handoff

Allied arrow impacts stop on the ally but deal no damage; player arrows retain their damage. The melee retreat threshold is 70%, so the player's 40-damage swing alone triggers retreat. The recorded script now waits for the cottage detour and turns toward the fighter before swinging, then turns back before escaping. Ordinary tours never spawn these fighters.

Baseline from WP-0060: melee health fell to 90 from an ally arrow, then 50 from the player, with Flee at 170; the spawn had no intervening wall. New per-tick health assertions pin 100 through tick 289 and 60 from 290 onward. Transition pins are Alert 82, Chase 142, Attack 284, Flee 290, Home 802. Position pins at ticks 151 and 201 show the route west of the wall and then south of its corner. Save continuation checks move from tick 170 to tick 290, inside the revised active swing, including fresh-process frame and dump comparisons. Only encounter goldens are regenerated.

Corrected round 2 timing: 50 melee fighters on the village green, using a 10 by 5 grid with one fighter moved to 0.7 m from the player. Each initially faces the player. The test asserts every fighter left Idle and at least one reached Attack; this run had all 50 engaged and three reaching Attack. It makes 600 calls to the actual encounter step with village physics and navmesh, covering ray-cast perception, decision making, navigation, local avoidance, capsule updates and melee execution; excludes rendering and other demo systems. Player health is restored each tick. Debug test build: 1.6799209 seconds total, 2.800 ms per tick for all 50, at load averages 1.39 / 4.19 / 12.30 (1 runnable out of 2632 tasks). This replaces the invalid round 1 measurement with 29 idle fighters and no attacks. Timing is informational; no threshold affects correctness. Reproduce with the commands above.

Release test build, same 600 ticks: 300.264825 ms total, 0.500 ms per tick for all 50, at load averages 5.98 / 4.99 / 12.39 (1 runnable out of 2622 tasks). All 50 engaged and three reached Attack. These are encounter-step costs, not full-frame costs.

Timing machine: AMD Ryzen 9 5950X, 16 cores. `make build TARGET_MAX=20` passed in round 1. Focused timing tests passed in debug and release in round 2. No version change or commit is made by this builder.

The encounter headless test passed in 245.78 seconds, comparing fresh-process dumps and exact save continuation at 100 and 290. All five regenerated goldens were inspected: hidden spawn at 20, corner approach at 200, close melee at 300, retreat at 400 and escape at 600. Obsolete encounter shots at 100 and 180 are removed. No golden outside the encounter is changed.

The first WPO verification passed the hostile tests but failed clippy `items_after_test_module` in ranged.rs. The regression module was moved to the end of the file; verification was rerun. `git diff --check` is clean.

Final validation: WPO verify passed focused hostile tests, `make lint`, formatting and workspace clippy, and set status to review. Explicit `make test` then passed all workspace targets and documentation tests, including all ten demo headless tests (330.32 seconds), unchanged non-encounter goldens, renderer lighting, terrain and pixel-stability tests. No remaining test failure.
