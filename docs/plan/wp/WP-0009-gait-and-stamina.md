---
id: WP-0009
title: Give the walker walk, run and a stamina-gated sprint
milestone: M2
lane: m2
status: done
depends_on: [WP-0008]
builder: code-hard
reviewer: review
owns: [crates/oxel-physics/src/walker.rs, crates/oxel-physics/src/lib.rs, games/demo/src/lib.rs, games/demo/tests/**, SPEC.md]
delegate: none
mode: single
skills: []
---

## Goal
The engine's walker moves at three gaits, walk, run and sprint, with sprint gated by stamina under the user's rules, so every game gets the same sprint feel and the demo's player can show walk, run and sprint animations (M2 step 6).

## Context
- The walker is `oxel_physics::Walker` with its input `Stride` (`crates/oxel-physics/src/walker.rs`, SPEC 5.13 "Walker"). Today `Walker::step` takes one `speed`.
- The user's rules for sprint:
  - Holding Shift sprints; tapping Shift turns sprint on, and it stays on until the player stops moving (no walk input) or runs out of stamina.
  - Stamina drains while sprinting and regenerates otherwise. When it hits 0, sprinting stops and cannot start again until stamina is back to at least 70.
  - If sprint is on (tapped or held) when stamina reaches 70 again, sprinting resumes by itself.
  - Holding Ctrl walks. Running is the default.
- Numbers (tunable, carried in a gait settings struct the game passes, not constants buried in the walker): walk 1.6 m/s, run 3.5 m/s, sprint 6.0 m/s; stamina 0 to 100, draining 12.5 per second while sprinting (about 8 s from full), regenerating 8.33 per second otherwise (about 12 s from empty), 70 to restart after exhaustion. Everything advances per fixed tick, deterministically.
- The walker reports its gait each tick (idle, walk, run, sprint), so games can pick animations and show stamina. WP-0010 uses it to animate the demo's player; this WP adds only the movement, the stamina and the report.
- The demo (`games/demo/src/lib.rs`) binds Shift to sprint and Ctrl to walk; its tour script holds Forward without either, so its paths stay the same, but its dumps gain the walker's new fields: rewrite the dump goldens and check that only those fields changed.
- barrow also builds a `Stride` and dumps its walker; it is a separate repository and breaks on the new fields. The orchestrator fixes it after the merge (the post-merge hook will report it).
- SPEC 5.13's Walker bullet is in owns: describe gaits and stamina there.

## Deliverables
- Gait and stamina in `Walker` and `Stride` (sprint pressed and held, walk held), driven by a gait settings struct; the gait reported each tick.
- The demo's bindings and its updated dump goldens.
- SPEC 5.13 describes gaits and stamina.
- Unit tests, table-driven where they fit.

## Steps
- [x] Add gaits, stamina and the sprint toggle to the walker.
- [x] Bind Shift and Ctrl in the demo; rewrite and check its dump goldens.
- [x] Update SPEC 5.13; tests.

## Acceptance criteria
1. Unit tests pin each rule over ticks: hold Shift sprints and releasing returns to run; a tap keeps sprint on until movement stops; stopping movement turns it off; stamina drains at the set rate while sprinting and regenerates otherwise; at 0 sprinting stops and cannot restart below 70; with sprint still on, it resumes at 70 by itself; Ctrl walks; speeds match the settings.
2. The walker reports idle, walk, run or sprint each tick, and stamina appears in the dump.
3. The demo's tour walks the same path as before (positions, eye and camera angles in its dump are unchanged); only the walker's new fields differ in the dump goldens, and every screenshot golden is unchanged.
4. Two runs give identical dumps; `make lint` passes.

## Verify
```
cargo test -p oxel-physics
cargo test -p oxel-demo
```

## Out of scope
- Animations, the player's body, a stamina bar on screen.
- barrow's update (the orchestrator does it after the merge).

## Progress log
- 2026-11-08 17:12 [runner] round 1 started for builder code-hard
- 2026-11-08 17:18 [builder claude-opus-medium] Gaits, stamina and sprint tap or hold in the walker; demo binds Shift and Ctrl; tour dump golden gains only the new fields; SPEC 5.13 and README updated; verifying
- 2026-11-08 17:18 [builder claude-opus-medium] demo bindings and golden done
- 2026-11-08 17:18 [builder claude-opus-medium] spec and tests done
- 2026-11-08 17:19 [runner] builder session ran on claude-opus-medium
- 2026-11-08 17:19 [runner] verification skipped: the builder's wpo verify passed on this tree (only the WP file changed since)
- 2026-11-08 17:22 [runner] reviewer session ran on claude-opus-high
- 2026-11-08 17:22 [runner] verified and review passed; done

## Review
### Review 1, round 1 (claude-opus-high for review, 2026-11-08 17:22)
I found no blocking problems in WP-0009, so it passes. There are three non-blocking findings below.

**Checks I ran:**
- **Lint:** `make lint` is clean.
- **Build:** `make build` built the release binary.
- **Try it:** `oxel-demo --help` and `oxel-demo play --help` show both subcommands and their flags. I didn't open a window. The headless command in the Try it section ran and wrote `state-000600.ron`, whose line 69 holds `gait: Run, stamina: 100.0, sprint_on: false, sprint_hold: None, exhausted: false`. The commands exist and show the work.
- **Tests:** `cargo test -p oxel-physics walker` gave 13 passed. `cargo test -p oxel-demo --lib sprint_and_walk` gave 1 passed.

**Acceptance criteria:**
- **AC1 (rules pinned over ticks):** each rule has a test that steps tick by tick. These cover hold against tap at the threshold (`tap` against `tap+1`), a tap lasting until movement stops, keys that cancel each other, drain and regen per tick to 1e-9, the cap at full, exhaustion at 479–481 ticks, no restart below 70, resuming after 504–506 ticks (both tapped and held), walk, and the speeds from the settings.
- **AC2 (gait reported, stamina dumped):** `Walker::gait` is set on every step, `Walker` and `Gait` derive `Serialize`, and the fields appear in the dump.
- **AC3 (same path, only new fields differ):** a word diff of `tour-600.ron` against `9f4d0c0353d9` changes one token, which only appends the five new fields. Feet, rig, facing and eye are the same. No PNG appears in `git status` or `git diff 9f4d0c0353d9 -- '*.png'`. `tour-600.ron` is the only dump golden.
- **AC4 (two runs, lint):** `headless.rs:56` compares the dumps of two fresh processes, and lint passes.
- **Callers:** the demo is the only `Walker::new`, `Walker::step` and `Stride` caller in the tree, and `--workspace --all-targets` lint compiles everything.
- **README:** the changes are limited to the new keybindings and action names, which is allowed.
- **Cargo.lock:** unchanged.
- **Determinism:** the new code has no hash maps, clocks or transcendental functions. The stamina arithmetic is plain f64 add, subtract and `min`, advanced by `TICK_DT`. The idle check is `wish != DVec3::ZERO`, which is exact when opposite keys cancel.
- **SPEC 5.13:** it matches the code, including the order (look, toggle, gait, walk, heading, rig), Walk beating Sprint without turning it off, the tap threshold and the defaults.

FINDING R1-F1 NON-BLOCKING games/demo/src/lib.rs:418
  Basis: Test gap. The demo's `frame` helper (`games/demo/src/lib.rs:377`) always passes `pressed = 0`, so `sprint_and_walk_change_the_gait` never exercises `sprint_pressed: input.pressed(Act::Sprint)` (lib.rs:351). Wiring it to the wrong action, or to `false`, would still pass. The walker starts timing a hold from `held` alone, so even a tap would still pass unless it is pressed and released inside one tick.
  Problem: The test claims Shift and Ctrl reach the walker, but only the held paths are checked.
  Fix: Add a case that builds a frame with the Sprint press bit set and then releases it, and assert `walker.sprint_on`.

FINDING R1-F2 NON-BLOCKING crates/oxel-physics/src/walker.rs:513
  Basis: Test precision. In `sprint_cannot_restart_below_seventy`, the loop stops at `stamina < 69.0`, and the gait sequence that follows only checks that sprinting eventually starts and keeps going. The test would pass with a restart threshold of 69.
  Problem: The "cannot restart below 70" rule is only pinned indirectly, through the 504–506 tick count in `running_out_stops_sprinting_until_seventy_then_a_kept_sprint_resumes`.
  Fix: Loop while the stamina at the start of the tick is below `restart`, then assert that the first Sprint tick began with stamina ≥ 70.

FINDING R1-F3 NON-BLOCKING games/demo/src/lib.rs:77
  Basis: Doc accuracy. The rustdoc says "a press keeps it on until movement stops", but only a press released within `Gaits::tap` ticks keeps sprint on. A longer hold returns to a run when released (`walker.rs` `time_tap`).
  Problem: The comment says something different from the behaviour and from SPEC 5.13.
  Fix: Change it to "a tap keeps it on until movement stops".

None of the three affects the verdict. I found nothing else wrong in the walker logic, the bindings, the SPEC text, the README, the golden or the Try it section.

VERDICT: PASS

## Try it
```
make build
target/release/oxel-demo play
```
Walk the gallery with WASD: that is the run (3.5 m/s, as before). Hold Ctrl to walk slowly. Hold Shift to sprint, and release to drop back to a run. Tap Shift and you keep sprinting, without holding it, until you let go of WASD. Sprint for about 8 s and it stops; tapping or holding Shift then does nothing until about 8.4 s of not sprinting has passed, and then a sprint that is still on resumes by itself. The gait and stamina show in a dump: `target/release/oxel-demo headless --adapter software --script games/demo/tests/scripts/tour.input.ron --dumps 600 --out /tmp/tour`, then look for `gait:` and `stamina:` in `/tmp/tour/state-000600.ron`.

## Handoff
- `oxel_physics::Gaits` (settings, `Default` = the WP numbers), `Gait` (Idle, Walk, Run, Sprint), and `Stride` gains `sprint_pressed`, `sprint_held` and `walk_held`. `Walker::step` takes `&Gaits` in place of `speed`; `Walker::new` takes a starting stamina. The walker gains the dumped fields `gait`, `stamina`, `sprint_on`, `sprint_hold` and `exhausted`.
- One implementation choice the rules left open: every hold starts with a press, so "a tap turns sprint on" needs a line between a tap and a hold. A press released within `Gaits::tap` ticks (default 15, 0.25 s) is a tap. A longer hold returns to run when released, as the rules say. SPEC 5.13 describes this.
- Ctrl beats Shift: holding walk walks, but sprint stays on, so letting go of Ctrl sprints again. Sprint is decided from the stamina at the start of the tick, so the tick that drains the last of it still sprints (480 ticks from full at the default rates).
- Tour golden: before editing anything I ran the tour with the old code. The new dump at tick 600 matches the old golden exactly in feet, rig yaw and pitch, facing and eye. The only change is the new fields, appended as `gait: Run, stamina: 100.0, sprint_on: false, sprint_hold: None, exhausted: false`. I updated that line by hand rather than with `make golden`, so no PNG was rewritten, and `tour_matches_goldens` passes against the unchanged screenshot goldens. The two-runs check in that test also passed.
- Tests: walker.rs has table-driven tests for speeds and gaits, hold against tap at the threshold (tap+1 ticks runs after release, tap ticks keeps sprinting), stopping and cancelled keys, drain and regen rates per tick, the cap at full, exhaustion at about 480 ticks and resuming at 70 after about 505 ticks (both tapped and held), and no restart below 70. The demo has a test checking that Shift and Ctrl reach the walker. `cargo test -p oxel-physics` passes, `cargo test -p oxel-demo` passes, and `make lint` is clean.
- barrow breaks on the new `Stride` fields and the new `Walker::new` and `Walker::step` signatures, which is expected (the orchestrator fixes it after the merge).
