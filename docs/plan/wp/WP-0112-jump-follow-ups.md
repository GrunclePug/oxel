---
id: WP-0112
title: Snap the ledge climb to the feet grid and make landings independent of jump history
milestone: M4
lane: bodies
status: done
depends_on: [WP-0058]
builder: code
reviewer: review
owns: [crates/oxel-physics/src/jump.rs, crates/oxel-physics/tests/**, games/demo/tests/jump.rs, games/demo/tests/golden/jump-*, docs/**]
delegate: none
mode: single
skills: []
---

## Goal
A ledge climb keeps the walker's feet on the same 2^-36 m grid as every other movement, and an ordinary fall plays and reports the same landing whether or not the walker has ever jumped.

## Context
- Two non-blocking findings from WP-0058's review (2026-11-15). Read WP-0058's Handoff and `crates/oxel-physics/src/jump.rs` first.
- **R1-F2 (`jump.rs` around 137):** the ledge climb writes `self.body.feet` straight from its eased interpolation, without the feet-grid snap that `crates/oxel-physics/src/lib.rs` applies (`FEET_GRID`, SPEC 5.9). So a climb far from the origin rounds differently from the same climb near it. Replays still match exactly.
- **R1-F1 (`jump.rs` around 1023):** once a walker has pressed jump, every ordinary fall afterwards plays the 8-tick landing clip and stores a fall distance. A walker that never jumped does neither, so the same fall looks and reports differently depending on history. Decide one rule: either every fall above a threshold lands with the clip, or only jumps do. Apply it to both walkers, and say which in docs.
- **R1-F4 test gaps to close here:**
  - a jump while wading;
  - the exact boundary ticks of the coyote window and the jump buffer, one tick inside and one outside;
  - the demo's bone-motion check should account for facing, or assert that the course never turns.
- Snapping may change climb dumps by about 1e-11 m. Name any changed golden or dump and say why; nothing else may change.

**Re-evaluation note (2026-11-16).**

Decision: revise. Both rounds failed the same translation-precision invariant. The
original step treated snapping the interpolation as the whole fix; the contract
must cover ledge detection, destination construction and interpolation together.
R1-F1 remains blocking: criterion 1 requires exact translated paths, and review 2
reports 64 differing paths in 200 real climbs despite all feet being on-grid.
The current `ledge()` still adds unsnapped offsets in realm coordinates before
queries; snapping its returned destination cannot recover precision already lost
in a cast. The review is supported by the WP; this is not a request for new moves
or different jump tuning.

Precision contract for `Physics::with_floating_origin()`, within SPEC 5.9's
supported grid range: identical on-grid starting feet, geometry and input,
translated by a horizontal chunk offset with matching physics origins, must give
identical climb admission, `Climb::to - offset`, and `feet - offset` at every tick
through completion and subsequent settling. Every climb foot position remains on
the 2^-36 m grid. Approximate equality or merely rounding the final world-space
position does not meet this contract.

Keep all derived probe points and the destination as small displacements from the
on-grid starting feet. Form each realm point only as
`from + physics.feet_on_grid(local_offset)`. This includes the wall-cast endpoint,
both downward-cast endpoints, the rise-clearance start, the corner and the overlap
destination. Compute hit-distance and clearance adjustments in the local offset
before snapping and adding `from`; do not append unsnapped realm-coordinate
adjustments afterwards. Retain the existing snapped local eased displacement for
each animation tick. Query inputs in physics-local coordinates must therefore
match before relying on their hit results. Keep this arithmetic in `jump.rs`;
`Physics::feet_on_grid` already leaves `Physics::new()` unsnapped. No shared-query
API change or additional owned path is needed.

Start with the real-path regression, not another hand-picked scripted endpoint:
use the existing 0.7 m ledge fixture, yaw `-0.40 + i * 0.02` for integer
`i = 0..40` (exclusive upper bound), and start x in
`{-0.5, -0.25, 0, 0.25, 0.5}`. Compare origin and `(12032, 0, -12032)` runs after
`follow`, requiring an actual climb in each of the 200 cases, identical relative
endpoints, and exact on-grid paths through all 36 climb ticks and the remaining
settling ticks of the existing 60-tick check. Include yaw -0.40 and -0.30 at x 0
as named diagnostics. Preserve the three scripted endpoint regressions. A failing
case must report yaw, start x and tick; do not fix it with a tolerance.

The existing landing rule, API docs, wading/timing tests and facing correction
need no redesign. The SPEC wording concern remains an owner-only clarification,
not an additional builder requirement or authorization to change SPEC.md. The
recorded `session-verify.log` contains successful format checks, `make lint` and
scoped clippy, but no `make test` execution. The next handoff must include an
actual successful `make test` run as criterion 4 requires, even if the WPO gate
selects only scoped checks, and use the measured test count (currently 11).

## Deliverables
- The climb snapped to the feet grid, one landing rule for every walker, and the missing tests.

## Steps
- [x] Add the real-ledge yaw/start-position sweep above and confirm it exposes R1-F1 before changing the implementation.
- [x] Build every ledge probe endpoint and the hit-derived destination from snapped local offsets under the precision contract above.
- [x] Snap the climb's eased local displacement and destination displacement through the existing grid helper; retain the three scripted endpoint regressions.
- [x] Pass the full real-ledge sweep with exact endpoints and per-tick paths, including settling; preserve unsnapped `Physics::new()` behavior and existing jump/climb replay tests.
- [x] Make landing independent of jump history; test a never-jumped walker and a jumped walker falling the same distance.
- [x] Add the wading-jump and boundary-tick tests and fix the bone-motion check's facing.
- [x] Run format, `make lint`, `make test` and the demo jump check; record actual results and name any changed golden or dump with its snapping-related reason.

## Acceptance criteria
1. A ledge climb's feet are always on the 2^-36 m grid. The far-origin and near-origin climbs match after removing the offset.
2. The same fall produces the same landing clip and fall record for a walker with or without jump history, and the rule is documented.
3. The wading jump, the coyote and buffer boundary ticks, and the facing-aware bone check are tested.
4. Any changed golden or dump is named with its reason. `make lint` and `make test` pass.

## Verify
```
make lint
make test
```

## Out of scope
- New traversal moves, or changes to jump tuning.
- The climb pose looking close to floating, which is a matter of look.

## Progress log
- 2026-11-16 09:04 [runner] the previous runner stopped mid-build; that round is not counted (0 rounds so far)
- 2026-11-16 09:04 [runner] round 1 started for builder code
- 2026-11-16 09:05 [builder gpt-sol-medium] Implemented shared climb grid snap, history-independent landing above 15 cm, wading and exact timing tests, facing-aware bone motion; targeted tests being checked
- 2026-11-16 09:05 [builder gpt-sol-medium] Landing history regression and wading plus boundary tests pass; no golden or dump changes
- 2026-11-16 09:05 [builder gpt-sol-medium] Facing-aware bone measurement implemented; all 10 targeted jump tests pass
- 2026-11-16 09:06 [builder gpt-sol-medium] Verification gate passed and set status to review; rustfmt fixed jump.rs; make lint and scoped clippy passed; no golden or dump files changed
- 2026-11-16 09:06 [runner] builder session ran on gpt-sol-medium
- 2026-11-16 09:06 [runner] verification skipped: the builder's wpo verify passed on this tree (only the WP file changed since)
- 2026-11-16 09:06 [runner] independent review: routes of gpt models are left out (the builder's)
- 2026-11-16 09:12 [runner] reviewer session ran on claude-opus-high
- 2026-11-16 09:12 [runner] review 1 requested changes: R1-F1
- 2026-11-16 09:12 [runner] round 2 started for builder code
- 2026-11-16 09:13 [builder gpt-sol-medium] Round 2 fixed local climb interpolation and destination snapping; 11 targeted tests and demo traversal pass at 0.133439 m/tick; API landing docs expanded; no golden or dump changes
- 2026-11-16 09:14 [runner] builder session ran on gpt-sol-medium
- 2026-11-16 09:14 [runner] verification skipped: the builder's wpo verify passed on this tree (only the WP file changed since)
- 2026-11-16 09:14 [runner] independent review: routes of gpt models are left out (the builder's)
- 2026-11-16 09:17 [runner] reviewer session ran on claude-opus-high
- 2026-11-16 09:17 [runner] review 2 requested changes: R1-F1
- 2026-11-16 09:17 [runner] re-evaluating: 2 rounds failed since the last re-evaluation
- 2026-11-16 09:20 [runner] evaluator session ran on gpt-sol-xhigh
- 2026-11-16 09:20 [runner] re-evaluation decided revise
- 2026-11-16 09:20 [runner] round 3 started for builder code
- 2026-11-16 09:21 [builder gpt-sol-medium] Added real-path sweep; unchanged ledge code fails yaw -0.40 x 0 at tick 1 with y 0.024787928676232696 versus 0.02478792863257695
- 2026-11-16 09:21 [builder gpt-sol-medium] All 200 real climbs plus named diagnostics match endpoints and all 60 path ticks exactly; all 11 jump tests pass after snapped local probe construction
- 2026-11-16 09:21 [builder gpt-sol-medium] Preserved three scripted endpoint regressions and unsnapped Physics::new behavior; real path sweep passes
- 2026-11-16 09:22 [builder gpt-sol-medium] Demo traversal passes with peak bone movement 0.133439 m/tick and unchanged goldens; fixed clippy needless_range_loop from first verification; full make test now running
- 2026-11-16 09:23 [builder gpt-sol-medium] Verification passed format, workspace lint and scoped clippy; sequential full make test running after prior concurrent sweep removed a test executable
- 2026-11-16 09:45 [builder gpt-sol-medium] Sequential full make test passed workspace all-targets and doctests with exit 0; verification passed format, make lint and scoped clippy; demo 1 passed 1 ignored at 0.133439 m/tick; no golden or dump changes
- 2026-11-16 09:45 [runner] builder session ran on gpt-sol-medium
- 2026-11-16 09:45 [runner] verification skipped: the builder's wpo verify passed on this tree (only the WP file changed since)
- 2026-11-16 09:45 [runner] independent review: routes of gpt models are left out (the builder's)
- 2026-11-16 09:48 [runner] reviewer session ran on claude-opus-high
- 2026-11-16 09:48 [runner] verified and review passed; done

## Re-evaluation
### After round 2 (gpt-sol-xhigh, 2026-11-16 09:20)
Revised [WP-0112](/home/grunclepug/code/.worktrees/oxel/t3-5b801167-da6d94b944f9f83d/docs/plan/wp/WP-0112-jump-follow-ups.md:29) with a precision contract covering probes, destination and interpolation, a 200-case regression, and required `make test` evidence.

R1-F1 remains blocking. Goals, acceptance criteria and review history are preserved. `git diff --check` passed.

DECISION: revise

## Review
### Review 1, round 1 (claude-opus-high for review, 2026-11-16 09:12)
RULING: no open findings in the ledger, so there is nothing to rule on.

FINDING R1-F1 BLOCKING crates/oxel-physics/src/jump.rs:137
  Basis: Acceptance criterion 1, "A ledge climb's feet are always on the 2^-36 m grid. The far-origin and near-origin climbs match after removing the offset." The defect reproduces on the real code path. I built a standalone test crate in the scratchpad that depends on this tree's `oxel-physics` and ran it with `cargo test --manifest-path <scratchpad>/repro/Cargo.toml -- --nocapture`. It runs each climb at offset 0 and at (12032, 0, -12032) and compares `feet - offset` tick by tick:
  - The WP's own scripted climb to (0, 0.72, -0.9): 0 of 36 ticks differ. This matches the WP test.
  - Scripted climb to (0, 0.72, -0.95): 2 of 36 differ. At tick 24 the near z is -0.24629629628907423 and the far z is -0.24629629630362615, a difference of -1.455e-11, which is one grid step.
  - Scripted climb to (0.25, 0.72, -0.9): 1 of 36 differs, in x at tick 33.
  - A real 0.7 m ledge climb (`forward + jump`, the same geometry as `ledges_fit_and_replay`): 1 of 61 ticks differs. At tick 23 z is -0.1135802469070768 near and -0.11358024692162871 far.
  Problem: `next` is worked out in realm coordinates. The lerp is `from*(1-s) + high*s` plus `(to-high)*e`, and at about 12 km from the origin the sum is rounded to f64's 2^-39 spacing before `feet_on_grid` rounds it to 2^-36. That double rounding flips one grid step whenever the true value lies near a half step. A Python model of the same arithmetic shows 1854 of 2000 random climbs at that offset differ somewhere along the path. `climb_grid_is_translation_invariant` passes only because of the endpoints it picked, so the Handoff's claim that the path "matches exactly after translation" holds for that single case only. Normal movement avoids this because `lib.rs:458-469` snaps in physics-local coordinates.
  Fix: build the climb from small offsets. Snap the per-tick offset `(high - from)*e1 + (to - high)*e2` with `feet_on_grid` and add it to the on-grid `from`, and snap `to - from` when the climb is created. Extend the test to several endpoints and to a real ledge climb at both offsets.

FINDING R1-F2 NON-BLOCKING crates/oxel-physics/src/jump.rs:105
  Basis: Acceptance criterion 2 asks that "the rule is documented". The rule is now written only in the WP's Handoff and, partly, in the `Airborne` doc comment ("created by a jump press or a fall over 15 cm"), so a game author reading the API would not find it.
  Problem: The public methods a game calls don't state the rule. `movement_clip` doesn't say that a landing with an impact-speed estimate above 0.15 m plays the 8-tick Landing clip whatever the jump history. `take_fall_distance` still says "in metres from the apex", which is wrong for ordinary falls; it now covers both stored landings above 0.15 m and the one-tick fallback below that.
  Fix: put the rule (threshold, clip, stored distance, small-contact fallback) in the doc comments of `movement_clip` and `take_fall_distance`.

No other problems found:
- **Landing rule (`jump.rs:226-260`):** walkers with and without jump history take the same path. `ordinary_landing_ignores_jump_history` would have failed before this change, because only the veteran played Landing.
- **Coyote test:** checks tick 4 (jumps) against tick 5 (doesn't); I traced the decrement order and those are the exact boundary ticks.
- **Buffer test:** presses at ticks 39 and 38 against the landing on tick 43; the trace agrees, and these are the exact boundary ticks.
- **Wading test:** goes through `Swimmer::step` in `Wading` mode and checks the rise, the upward speed and the `Takeoff` clip.
- **Demo bone-motion check:** now uses `DQuat::from_rotation_y(walker.facing)`, the same rotation the renderer applies to the instance (`jump.rs:181` in the demo test, and `walk.rs:421`).
- **Determinism:** nothing new. No hash containers, no wall clock, no std transcendental functions.
- **Lines over 100 characters:** none in the changed files.
- **Try it commands:** `cargo test -p oxel-physics --lib jump` ran 10 tests, all passed. `make -C games/demo jump` maps to `cargo test -p oxel-demo --test jump -- --nocapture`, which I ran: `scripted_jump_and_climb` passed with peak bone motion 0.133439 m/tick, and `climb_reach_sweep` was ignored, as intended.

ORCHESTRATOR: SPEC 5.x (line 450) says only how `take_fall_distance` measures distance. Adding the landing-clip rule there ("ordinary landings above 0.15 m play the landing clip regardless of jump history") would need the owner's approval because it changes the spec. Line 451 says absent movement history leaves "existing saves and dumps unchanged"; that is now true only for walkers that never fall more than 15 cm.

VERDICT: CHANGES_REQUESTED
### Review 2, round 2 (claude-opus-high for review, 2026-11-16 09:17)
RULING R1-F1 STILL-OPEN: The fix closes the scripted cases and keeps the feet on the grid, but real ledge climbs still take different paths near the origin and far from it. Criterion 1's second sentence, "The far-origin and near-origin climbs match after removing the offset.", still fails on the real code path.
  - **What changed:** the climb path is now built from snapped local displacements (`jump.rs:142-144`) and the destination is snapped relative to `before` (`jump.rs:180`). The interpolation itself is therefore now translation-invariant.
  - **What still differs:** the destination `to` that `ledge()` returns. `ledge()` builds its probe points in realm coordinates (`jump.rs:276-293`): `from + direction * 0.3`, `high = from + ahead + ...`, then `to = high - Y*hit.distance + Y*0.02`. At 12 km those sums round to f64's 2^-39 spacing, so rapier gets slightly different local cast origins. Its `hit.distance` then changes by up to a few nanometres, which moves `to.y`.
  - **Reproduction:** I built a standalone crate at `/tmp/claude-1000/-home-grunclepug-code--worktrees-oxel-t3-5b801167-da6d94b944f9f83d/ed3031f1-fe29-4eb2-a1bf-3bbaeb6ced71/scratchpad/repro`, depending on this tree's `oxel-physics`, and ran `cargo run --release --manifest-path <that dir>/Cargo.toml`.
    - It uses the same geometry as `real_ledge_grid_is_translation_invariant`: `Physics::with_floating_origin`, `follow(offset)`, a 0.7 m box at z = -1, and `forward + jump`.
    - It sweeps `Walker::new` yaw from -0.40 to 0.38 in steps of 0.02, with start x in {-0.5, -0.25, 0, 0.25, 0.5}, at offsets 0 and (12032, 0, -12032).
    - Output: `climbs 200, paths differing 64, off-grid runs 0`. All 64 differ at the final resting position, not just one grid step on the way.
    - At yaw -0.30, x 0: tick 2 y is 0.02478792866168078 near and 0.024787928676232696 far.
    - At yaw -0.40, x 0: the final feet are (0.350476508072461, 0.7199999958829721, -0.8289548946049763) near and (0.350476508072461, 0.7199999989388743, -0.8289548946049763) far, about 3e-9 m apart.
  - **Why the tests pass:** `real_ledge_grid_is_translation_invariant` checks only yaw 0 at x 0, which is one of the 136 cases that happen to match. All 11 targeted tests pass (`cargo test -p oxel-physics --lib jump`), and the grid half of criterion 1 holds: no off-grid feet in any of the 200 runs.
  - **Fix:** in `ledge()`, build every probe point as `from` plus a grid-snapped local offset (`physics.feet_on_grid(ahead)`, `feet_on_grid(direction * 0.3)`, and so on), so the sums are exact and rapier gets the same local inputs at any offset. Extend the real-ledge test to several yaws and start positions, for example the sweep above.

No new findings. I checked the rest of round 2 and found no problems:
- **Climb interpolation:** with `from` on the grid, `from + feet_on_grid(displacement)` is exact within 2^17 m. `high - from` and `to - high` are small or exact (Sterbenz).
- **Landing docs (R1-F2, non-blocking):** the doc comments on `movement_clip` and `take_fall_distance` now state the 0.15 m threshold, the 8-tick `Landing`, the stored distance and the one-tick fallback for smaller contacts. They match `jump.rs:227-247`.
- **Landing rule, timing and wading tests, demo facing fix:** these are unchanged since review 1 and still correct.
- **Determinism:** nothing new.
- **Try it:** `cargo test -p oxel-physics --lib jump` runs 11 tests and all pass. The Handoff says 10 in one place and 11 in another; 11 is correct.

ORCHESTRATOR: Review 1's spec note still applies. SPEC line 451 says that absent movement history leaves "existing saves and dumps unchanged". That now holds only for walkers that never fall more than 15 cm. Changing the spec to match needs the owner's approval.

VERDICT: CHANGES_REQUESTED
### Review 3, round 3 (claude-opus-high for review, 2026-11-16 09:48)
RULING R1-F1 RESOLVED: Both halves of criterion 1 now hold on the real code path: "A ledge climb's feet are always on the 2^-36 m grid. The far-origin and near-origin climbs match after removing the offset."
  - **The fix:** `ledge()` (`crates/oxel-physics/src/jump.rs:271-314`) now builds every probe point as `from + physics.feet_on_grid(local_offset)`. That covers the wall-cast end, the high point, the downward-cast end, `to`, `corner` and the rise start. It also works out the hit-distance and 0.02 m adjustments in the local offset before snapping. A climb's `from` is on the grid and the origin is a chunk corner, so every sum is exact and rapier gets identical local inputs at any offset.
  - **Review 2's repro, widened:** I built a standalone crate depending on this tree's `oxel-physics` and ran `cargo run --release --manifest-path /tmp/claude-1000/-home-grunclepug-code--worktrees-oxel-t3-5b801167-da6d94b944f9f83d/a44f082c-32c8-4a66-89b6-86c24d39cced/scratchpad/repro/Cargo.toml`. It covers:
    - offsets (12032, 0, -12032), (-50048, 0, 70016) and (100032, 0, 100032);
    - ledge heights 0.4, 0.7 and 0.95 m;
    - jumping at once, or after a 7-tick walk-up;
    - yaw from -0.60 to 0.60 in steps of 0.02;
    - seven start x values with a non-zero start z, all on the grid.
  - **Result:** `cases 7686, climbs 6552, admission diffs 0, path diffs 0, off-grid 0`. Unlike review 2's harness, this one also compares cases that don't climb, so a difference in whether a climb is admitted would show up.
  - **Off-grid starts:** my first run, with starts off the grid, differed already at tick 0, before any climb. That case is outside the WP's precision contract ("identical on-grid starting feet") and comes from the walker start, not from the climb.
  - **In-tree tests:** `cargo test -p oxel-physics --lib jump` ran 11 tests and all passed, including `real_ledge_grid_is_translation_invariant`. That test is the 200-case sweep the WP specifies, with the two named diagnostics and per-tick failure messages, and no tolerance.

No new findings. I checked the rest and found no problems:
- **`corner` versus `to`:** `on_grid` works per component, so `corner.y == to.y` exactly and its x and z are `from`'s. This matches the old `from.with_y(to.y)` under the grid.
- **`Physics::new()`:** `feet_on_grid` does nothing there, so nothing is snapped. The changed order of additions and the switch from `lerp` to a displacement can move climb positions by about one ulp compared with before. The only consumer is the demo's `Physics::new()` course, and its six `jump-climb-*` goldens still pass under tolerance and are unmodified (`git status` shows no golden changes). This matches the Handoff's statement that no golden or dump changed.
- **Landing rule, docs, wading and timing tests, demo facing fix:** unchanged since reviews 1 and 2, and still correct. `make -C games/demo jump` passed 1 test and ignored 1, with a peak bone motion of 0.133439 m/tick, as the Handoff says.
- **Criterion 4:** `/tmp/wp-0112-make-test.log` was written at 09:45, after the last edit to `jump.rs` at 09:22. It contains `cargo test --workspace --all-targets`, then `cargo test --workspace --doc`. All 90 "test result" lines are ok and none failed, and it includes `real_ledge_grid_is_translation_invariant` and `scripted_jump_and_climb`. The Handoff's test count of 11 is correct.
- **Determinism:** nothing new. No hash containers, no wall-clock time, no std transcendental functions.
- **Try it:** both commands exist and show the work.
- **Scope:** README.md, Cargo.lock and SPEC.md are untouched. Every changed path is within the WP's owns.

ORCHESTRATOR: Review 1's spec note still applies. SPEC line 451 says that absent movement history leaves "existing saves and dumps unchanged". That now holds only for walkers that never fall more than 15 cm. Changing the spec to match needs the owner's approval.

VERDICT: PASS

## Try it

```sh
cargo test -p oxel-physics --lib jump
make -C games/demo jump
```

Expect the jump tests to pass, including grid translation, matching ordinary landings, wading and timing boundaries. The demo replays the gap and ledge course, checks facing-aware bone motion and compares the existing six screenshots.

## Handoff

Round 3 builds every ledge query endpoint and the hit-derived destination as the on-grid starting feet plus a snapped local displacement. Wall, downward, rise and corner probes therefore reach physics with identical local inputs after horizontal chunk translation. Eased climb movement retains its snapped local displacement; Physics::new remains unsnapped.

Before the fix, the expanded real-path regression failed at yaw -0.40, start x 0, tick 1: near y 0.024787928676232696 versus translated y 0.02478792863257695. After the fix, all 200 yaw/start combinations and the named -0.40/-0.30 diagnostics admit an actual climb, match relative destinations and every one of 60 movement/settling ticks exactly, and keep all feet on-grid. The three scripted endpoint regressions remain. All 11 targeted jump tests pass.

Ordinary falls with impact-speed distance above 0.15 m play the eight-tick landing clip and save the distance regardless of jump history. Smaller contacts retain the one-shot impact-speed fallback without the landing clip. Jump landings retain their saved-apex distance. API docs describe this rule. Wading, coyote ticks 4/5, buffer ticks 39/38 and facing-aware bone checks remain covered.

No golden or dump files changed. Verification passed cargo fmt --all --check, make lint and scoped clippy. A separate sequential make test completed successfully (workspace all-targets and doctests), exit 0; output is in /tmp/wp-0112-make-test.log. The first concurrent attempt failed because a test executable disappeared during verification cleanup; the sequential rerun passed. The first verification also caught needless_range_loop in the new test, corrected with zip and enumerate.

Demo jump check: 1 passed, 1 intentionally ignored; maximum bone movement 0.133439 m/tick. Targeted jump check: 11 passed, 0 failed. No version bump, commit or reviewer started in this builder session.
