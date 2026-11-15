---
id: WP-0099
title: Make two door-sequence checks able to fail
milestone: M4
lane: life
status: done
depends_on: [WP-0097]
builder: code
reviewer: review
owns: [crates/oxel-nav/src/door.rs, crates/oxel-nav/tests/**]
delegate: none
mode: single
skills: []
---

## Goal
Two checks in the interrupted-door tests that currently pass whatever the code does now catch a regression.

## Context
- Follows WP-0097 (door-sequence test gaps), whose review passed with two non-blocking findings in `crates/oxel-nav/src/door.rs`. Tests only.
- **R1-F1 (around 447):** scenario 5's check that the resident is interrupted by `auto_close` can't fail: it also counts the resident closing the door behind herself. Count the interruption only when the door goes from `Open` to `Closing` inside `physics.step_door` (the auto-close path), and confirm the check fails if auto-close is disabled.
- **R1-F2 (around 338):** the reverse run of scenario 4 never exercises off-mesh approach projection: its override point `(10, 0, -2)` lies outside the house, so the fallback is always taken. Pick an off-mesh point near a house wall, so the approach must project onto the mesh inside the house, and assert the approach lands inside.

## Deliverables
- The two corrected checks, each shown to fail against a deliberately broken variant (state how in the Handoff).

## Steps
- [x] R1-F1: count only auto-close interruptions; show it fails with auto-close off.
- [x] R1-F2: off-mesh point near a wall; assert the approach lands inside the house.

## Acceptance criteria
1. Both checks pass on the current code and fail against a broken variant (described in the Handoff).
2. Other navigation tests, pins and goldens unchanged. `make lint` and `make test` pass.

## Verify
```
cargo test -p oxel-nav interrupted_door_sequences
make lint
make test
```

## Out of scope
- Behaviour changes.

## Progress log
- 2026-11-14 19:25 [runner] round 1 started for builder code
- 2026-11-14 19:27 [builder gpt-sol-medium] Tightened auto-close transition detection and reverse projection fixture; targeted test waiting for shared Cargo build lock.
- 2026-11-14 19:28 [builder gpt-sol-medium] Corrected test passes (1 passed); disabling auto-close fails scenario 5 (exit 101). Restored auto-close; checking retained unprojected endpoint mutation next.
- 2026-11-14 19:29 [builder gpt-sol-medium] Reverse off-mesh endpoint mutation fails inward projection assertion (exit 101); both mutations restored and evidence recorded. Running verification.
- 2026-11-14 19:30 [runner] builder session ran on gpt-sol-medium
- 2026-11-14 19:30 [runner] verification skipped: the builder's wpo verify passed on this tree (only the WP file changed since)
- 2026-11-14 19:30 [runner] independent review: routes of gpt models are left out (the builder's)
- 2026-11-14 19:32 [runner] reviewer session ran on claude-opus-high
- 2026-11-14 19:32 [runner] verified and review passed; done

## Review
### Review 1, round 1 (claude-opus-high for review, 2026-11-14 19:32)
I found no blocking problems in WP-0099. The one finding is a weak sanity check that doesn't affect the verdict. The targeted test passes when I run it (`cargo test -p oxel-nav interrupted_door_sequences`: 1 passed, 52 filtered out, 25.51 s). I didn't re-run `make lint` or `make test`, because the runner's verify already passed on this tree.

**First check (scenario 5, auto-close interruption).** It now counts an interruption only when the door goes from `Open` to `Closing` inside `physics.step_door`. In `Door::stepped` (`crates/oxel-core/src/door.rs:166-172`), the only way `step_door` moves a door from `Open` to `Closing` is the `auto_close` timer. The resident's close-behind `toggle()` happens before `state_before_step` is captured, so it is no longer counted. Scenario 5 starts with `interrupted = false`, because `(2..5)` leaves 5 out. With `auto_close = None` the transition can't happen and `assert!(interrupted)` fails, which matches the Handoff's mutation result. This is correct.

**Second check (reverse scenario 4, off-mesh approach).** With nav radius 0.4 and the north wall face at z=6.1, the requested point (10, 0, 6.2) is horizontally off the mesh. The step tries the saved approach first (`npc.rs:284-285`), and a projected endpoint lands just inside the wall, at z between 6.2 and 7.0. The fallback stand-offs go 1.88 m × (1.5, 2.0, …) from the doorway at z=14. The first one, at about z=11.2, is safe and reachable, so if projection broke, that one would be chosen and the `< 7.0` bound would fail. The x bound and the z bounds together confirm the approach lands inside the house. This is correct.

**Other checks.** The diff is tests only and stays within the WP's `owns`, with no behaviour, pin or golden changes. The Try it command exists, passes, and matches its description: one test covering both directions and both fallback policies.

FINDING R1-F1 NON-BLOCKING crates/oxel-nav/src/door.rs:149-156
  Basis: The Handoff says "The fixture checks that it is off mesh", but this check passes even for a point that is on the mesh. The real proof is the `approach.z > 6.2` assertion after the step, so the WP's goal is still met.
  Problem: `assert!(projected.distance(progress.approach) > 0.05)` compares full 3D distance. The query point has y=0.0 and the mesh surface sits at about y=0.1 (the Handoff's own output shows `y = 0.10003662109375`). Every projection is therefore about 0.1 away, so the assertion would also pass for a point well inside the mesh.
  Fix: Compare horizontal distance only, for example `(projected - progress.approach).with_y(0.0).length() > 0.05`.

VERDICT: PASS

## Try it

```sh
cargo test -p oxel-nav interrupted_door_sequences
```

Expect one passing test covering both travel directions and both fallback policies.

## Handoff

Tests only: scenario 5 counts an interruption only across an Open-to-Closing
transition inside physics.step_door, while the resident is crossing. The reverse
scenario 4 target is (10, 0, 6.2), in the north wall erosion margin. The fixture
checks that it is off mesh and requires the resulting approach inside the house,
strictly inward of z=6.2 and below z=7, excluding the doorway fallback.

Mutation evidence (each temporary mutation restored):
- Replaced scenario 5 auto_close Some(20) with None: targeted test failed at
  the scenario 5 interruption assertion, exit 101 (3.65 s).
- After the reverse scenario 4 step, forced the saved approach z back to the
  requested 6.2, simulating retention of an unprojected endpoint: targeted test
  failed at the inward-projection assertion with DVec3(10.0, 0.10003662109375,
  6.2), exit 101 (10.80 s). An initial inclusive lower bound accepted this
  mutation; the final strict bound rejects it.
- Before mutations, the corrected fixture passed: 1 passed, 52 filtered out
  (14.13 s). Final restored checks are run by WPO verify below.

No behavior, navigation pins, or golden images changed. No version bump or commit;
those belong to the orchestrator.
