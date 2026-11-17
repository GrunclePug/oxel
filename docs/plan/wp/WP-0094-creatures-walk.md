---
id: WP-0094
title: Let a creature walk, turn and navigate with a shape that fits a long body
milestone: M4
lane: creatures
status: done
depends_on: [WP-0092, WP-0093, WP-0058, WP-0082, WP-0090, WP-0113]
builder: code-hard
reviewer: review
owns: [crates/oxel-physics/src/walker.rs, crates/oxel-physics/src/lib.rs, crates/oxel-physics/src/door.rs, crates/oxel-physics/tests/**, crates/oxel-core/src/npc.rs, crates/oxel-core/src/anim_state.rs, crates/oxel-core/tests/**, crates/oxel-nav/src/npc.rs, crates/oxel-nav/src/tile.rs, crates/oxel-nav/src/lib.rs, crates/oxel-nav/tests/**, games/demo/src/**, games/demo/tests/**, games/demo/data/**, SPEC.md, docs/**]
delegate: none
mode: single
skills: []
---

## Goal
A four-legged creature body (WP-0092) with its clips (WP-0093) walks, runs, turns in place and follows a route across slopes and small steps without its long body passing through walls, doors or other characters.

## Context
- Follows WP-0092 and WP-0093. It changes `crates/oxel-physics/src/walker.rs`, which WP-0057, WP-0058 and WP-0082 rework, and resident navigation in `crates/oxel-nav/src/npc.rs`, which WP-0090 changes, so it waits for all of them. SPEC 5.9 (the capsule character controller), 5.13 (walkers and gaits), 5.14 (navigation, agent radius and height, avoidance, doors), 5.15 (animation state).
- **The shape (the core decision):** today's walker is one upright capsule sized for a person. A creature is 0.6-1.0 m at the shoulder and 0.8-2.5 m long in full body extent, head and tail included (WP-0092's approved ranges); cover that whole range, not only the demo's creature. A capsule only as wide as the body lets the head and tail pass through walls, so the shape's clearance must cover the whole body for movement, the arc a long body sweeps when it turns, navigation (agent radius), character avoidance and door swings. Measure the options before choosing: for example a horizontal capsule along the body (if rapier's `KinematicCharacterController` handles it on slopes and steps), a compound of fore and hind upright capsules moved as one, or an upright capsule covering the body's length with turning limited where it doesn't fit. Choose by fit, step-up and slope behaviour and per-tick cost; say why in the Handoff.
- **Navigation:** per-kind agent radius and height. Either bake a navmesh per agent kind or use the most conservative agent; pick and say why. `npc::move_to` drives the creature like a resident or hostile.
- **Animation:** the walker's gait state selects the creature's clips (WP-0093) by speed; turning in place uses its walk, not the human turn steps.
- Determinism and saves: the creature's walker state saves and continues exactly; same seed and inputs give identical dumps.
- SPEC wording: decide with Sol at the time, under the owner's standing instruction.

**Re-evaluation note (2026-11-16).** Round 1 found a real ownership gap:
`Physics::step_door` and `leaf_touches` in `crates/oxel-physics/src/door.rs`
accept only `(Capsule, DVec3)`, and the latter constructs an upright Rapier
capsule internally. The measured cylinder needs to participate in that same
door-swing policy. `owns` now includes this file; all other WPs whose ownership
covers it are done. Extend the existing policy for creature envelopes while
preserving human behavior, rather than duplicating door stepping elsewhere.
This calls for a scope correction, not a higher builder tier or a split.

Keep the shape experiment and report as the starting evidence, not completed
acceptance tests. Its centered boxes use a fixed 0.4 m width and full box
heights, not shoulder heights. Derive production clearance from the complete
authored rest bounds, including offsets, head and tail, and use it consistently
for movement, turns, navigation, avoidance and door swings. A conservative
shape may refuse passages it cannot fit, as the Context permits, but a refused
entry alone does not exercise criterion 1's turn inside a 2 m corridor: test
that turn with fitting bounds and test that oversized bounds cannot enter.
Keep the full supported size range and every acceptance criterion unchanged.

## Deliverables
- The creature's collision shape and controller, per-kind navigation agents, gait selection, tests, SPEC text.

## Steps
- [x] Measure the shape options; choose.
- [x] Integrate the chosen envelope into walker movement and existing door-swing checks; add rest-bounds clearance tests for walls, turns, the 2 m corridor and open/closed doorways across the supported sizes.
- [x] Verify walking and running over the 20 degree slope and 15 cm step with the production controller; document its supported step limit.
- [x] Integrate per-kind navigation radius and height plus mixed-character avoidance; test route arrival and body clearance along the actual path, and two creatures with a person.
- [x] Select creature clips by gait and use the walk clip while turning in place; test exact continuation from walking and turning saves and identical repeated-run dumps.
- [x] Update SPEC and the Handoff, preserve existing scenarios, pins, goldens and dumps, and finish with WPO verification of `make lint` and `make test`.

## Acceptance criteria
1. Measurable cases, each a test with the chosen shape: no part of the creature's rest-pose bounds enters a wall while walking along it, turning in place beside it, or turning in a 2 m corridor; it climbs a 20 degree slope and steps up 15 cm (state the step limit it supports); it passes through an open doorway and is stopped by a closed one; two creatures and a person avoid each other.
2. It follows a navmesh route around obstacles to a target and arrives, with an agent radius that keeps its body clear of the obstacles (a test checks clearance along the path).
3. A save while walking or turning continues identically; dumps are identical across runs.
4. Existing scenarios, pins, goldens and dumps are unchanged. `make lint` and `make test` pass.

## Verify
```
make lint
make test
```

## Out of scope
- Hits, the lunge attack and hostile behaviour (WP-0095); foot planting on slopes for creatures.

## Progress log
- 2026-11-16 17:41 [runner] round 1 started for builder code-hard
- 2026-11-16 17:44 [builder gpt-sol-high] Inspected walker movement, navigation erosion and capsule-only door swing checks. Measuring body-envelope candidates against slopes and steps before choosing the representation.
- 2026-11-16 17:48 [builder gpt-sol-high] Measured four enclosing shapes over six sizes; selected cylinder with per-kind navigation. Diagnostic and pinned human walk test pass. Evidence and remaining work recorded in Handoff. Blocked: please add crates/oxel-physics/src/door.rs to WP ownership so existing capsule-only door swing checks can accept the creature envelope without duplicating door collision policy.
- 2026-11-16 17:48 [builder gpt-sol-high] Scoped physics clippy passed after the profiling annotation; diff whitespace check passed. WP remains blocked on door.rs ownership expansion; production behavior is unchanged.
- 2026-11-16 17:48 [runner] builder session ran on gpt-sol-high
- 2026-11-16 17:48 [runner] builder reported blocked; a re-evaluation decides whether the block is real
- 2026-11-16 17:48 [runner] re-evaluating: its builder reported itself blocked
- 2026-11-16 17:51 [runner] evaluator session ran on gpt-sol-xhigh
- 2026-11-16 17:51 [runner] re-evaluation decided revise
- 2026-11-16 17:51 [runner] round 2 started for builder code-hard
- 2026-11-16 17:55 [builder gpt-sol-high] Integrated rest-bound cylinder movement and mixed door envelopes; production wall, corridor, oversized-entry, slope, step, doorway and save tests pass (4 tests); navigation and authored clip coverage next.
- 2026-11-16 17:56 [builder gpt-sol-high] Production walk/run ramp and 15 cm step coverage passes; per-kind nav settings and mixed avoidance tests pass, including actual-path obstacle clearance and arrival across all six sizes.
- 2026-11-16 17:58 [builder gpt-sol-high] Per-kind navigation and mixed avoidance tests passed (2); authored yard-wolf bounds and gait/turn clip test passed (1); original pinned human walk passed (1). The no-default-features demo test attempt failed on the existing stairs.rs reference to client-gated walk; normal features pass.
- 2026-11-16 17:58 [builder gpt-sol-high] Walking and active-turn serialization continue identically with rebuilt physics; repeated serialized traces match. Added authored clip mapping and full-body clearance derivation; SPEC and controller report updated.
- 2026-11-16 17:58 [builder gpt-sol-high] Implementation and acceptance evidence documented; existing reference data untouched. Running required WPO lint/test and ownership gates.
- 2026-11-16 18:35 [builder gpt-sol-high] Direct make test passed: all workspace targets and documentation tests, including existing goldens, pins, legacy saves and every new creature regression. WPO verify had passed lint, formatting, scoped clippy and ownership but omitted make test from its log; direct full run supplies that evidence. Release build next.
- 2026-11-16 18:37 [builder gpt-sol-high] All acceptance tests and existing workspace/golden/legacy checks passed in direct make test; make build passed (release 59.14 seconds). Handoff contains measured shape choice, supported 15 cm step limit, per-kind mesh decision, failures and final evidence. Final WPO verification follows.
- 2026-11-16 18:37 [runner] builder session ran on gpt-sol-high
- 2026-11-16 18:37 [runner] verification skipped: the builder's wpo verify passed on this tree (only the WP file changed since)
- 2026-11-16 18:38 [runner] independent review: routes of gpt models are left out (the builder's)
- 2026-11-16 18:41 [runner] reviewer session ran on claude-opus-high
- 2026-11-16 18:41 [runner] verified and review passed; done

## Re-evaluation
### After round 1 (gpt-sol-xhigh, 2026-11-16 17:51)
Revised [WP-0094](/home/grunclepug/code/.worktrees/oxel/t3-6dc680c4-5bbce5c8c722db0b/docs/plan/wp/WP-0094-creatures-walk.md): confirmed the ownership gap, added `door.rs`, and broke remaining work into smaller steps. All acceptance criteria remain unchanged.

Validation: whitespace check passed; WPO lint reported 0 errors and 1 overlap warning with WP-0061.

DECISION: revise

## Review
### Review 1, round 2 (claude-opus-high for review, 2026-11-16 18:41)
No finding blocks WP-0094; there are four non-blocking findings. I ran every Try-it command and they all pass: the diagnostic (1 passed), physics `creature_` (5 passed, 1 ignored), nav `creature` (2), the demo's yard-wolf clip test (1), and the existing human walk test (1). The cylinder numbers the diagnostic printed match the table in `docs/creature-controller-options.md`. Changing `step_door` and `leaf_touches` to call the new envelope versions keeps the human capsule shape the same, and the README change only covers what this WP adds. I re-checked the SPEC and doc claims (radius formula, feet at the bottom of the bounds, `model_origin`, 15 cm step / 20 cm snap / 2 cm skin, `climb` 0.15, size sweeps, door cases) against the code and found them accurate. I found no determinism problems: the new simulation code uses `libm::hypot`, a fixed timestep and no hash maps, and the only `Instant` sits in the ignored diagnostic behind an `#[expect]`.

The ledger had no open findings, so there are no rulings.

FINDING R1-F1 NON-BLOCKING crates/oxel-physics/src/walker.rs:886
  Basis: Matters because the `Capsule` doc (crates/oxel-physics/src/lib.rs:72) says height is "at least twice the radius". Creature clearance breaks that rule (e.g. radius 0.854 with height 0.9), and existing capsule-only code reads `walker.body.capsule` as if the rule held.
  Problem: `local_clear_from` (crates/oxel-nav/src/npc.rs:921) loops `while height <= capsule.height - capsule.radius`. For a wide creature that condition is false from the start, so the physics sphere sweep never runs on avoidance detours. Only the navmesh raycast checks them, which misses colliders that were never baked into the mesh. `overlaps_capsule` (lib.rs:739) and `hit.rs:147` clamp `half_height()` to 0 and build a sphere of radius r centred at h/2, which reaches below the feet. Nothing in this WP calls them with a creature, but `npc::step_with_doors` and later hit probes (WP-0095) will.
  Fix: Give `local_clear_from` and `overlaps_capsule` a creature path, for example by passing `Walker::envelope()` and sweeping or overlapping the cylinder, or at least sweep one sphere at the centre when height < 2·radius.

FINDING R1-F2 NON-BLOCKING crates/oxel-nav/src/npc.rs:1186
  Basis: Matters for criterion 2, "with an agent radius that keeps its body clear of the obstacles". The test checks clearance on the path the body actually took. The cylinder's own collision with the obstacle box already guarantees that distance, so the test would still pass with a wrong or zero agent radius in `Config::for_creature`.
  Problem: The test cannot fail on the thing it is named for (per-kind agent radius).
  Fix: Also check the planned navmesh waypoints and segments (`nav.path(...)`) against the obstacle footprint at ≥ `clearance().radius`, or assert that a mesh baked at the human radius gives a path closer than that.

FINDING R1-F3 NON-BLOCKING games/demo/src/creatures.rs:11
  Basis: Matters because `assets::asset_set()` is the generated `AssetSet::build_with(SOURCES, BINARIES)` (crates/oxel-asset/src/build.rs:386), which rebuilds every asset on each call.
  Problem: `yard_wolf()` is a public spawn helper and rebuilds the whole asset set every time it creates a wolf.
  Fix: Take `&AssetSet` or `&BodyData`, or the envelope itself, instead of building the set inside the helper.

FINDING R1-F4 NON-BLOCKING crates/oxel-physics/src/lib.rs:90
  Basis: Matters because of the project rule "A panic means a bug, never bad input." `CreatureEnvelope` derives `Deserialize` on private fields, so a save file can bypass `from_bounds` validation.
  Problem: A save with a negative or NaN `radius` or `height` loads, then reaches `SharedShape::cylinder` in `move_envelope`, which gives undefined controller behaviour or a panic. The existing `Capsule` has the same exposure.
  Fix: Deserialize through `from_bounds`-style validation, for example `#[serde(try_from = ...)]`, and reject non-finite or non-positive values.

ORCHESTRATOR: The SPEC says "Mixed `Walker::envelope` snapshots feed `step_door_envelopes`", but `oxel-nav`'s resident door stepping (crates/oxel-nav/src/door.rs:273, 795) still passes capsules to `step_door`. That works out horizontally, because `half_height` clamps to a sphere of the same radius at mid-height. Moving `npc::step_with_doors` to envelopes, along with R1-F1, belongs in WP-0095 or a follow-up WP; `oxel-nav/src/door.rs` is not in this WP's `owns`.

VERDICT: PASS

## Try it

```sh
cargo test -p oxel-physics creature_shape_options --lib -- --ignored --nocapture
cargo test -p oxel-physics creature_ --lib
cargo test -p oxel-nav creature --lib
cargo test -p oxel-demo authored_creature_bounds_and_gait_clips --lib
cargo test -p oxel-physics walking_matches_the_recorded_walk_exactly --lib
```

The optional diagnostic prints four shape candidates and costs across six sizes.
The normal tests exercise production cylinder movement, full rest-bound wall and
turn clearance, fitting and oversized corridors, doors, slopes, steps, per-kind
route clearance, mixed avoidance, saved continuation and authored gait clips.
All should pass; the diagnostic remains ignored in ordinary runs.

## Handoff

Implemented the cylinder selected by the round-one experiment: it encloses the
complete turning arc without the vertical lift of the other measured options,
with diagnostic cost 5.96–7.32 microseconds/tick. Production bounds come from all
full-detail rest vertices, including offsets, head and tail. Model origins account
for the authored bounds bottom. The conservative cylinder may reject narrow
passages; fitting bodies turn inside a 2 m corridor and oversized bodies cannot
enter. Supported steps are 15 cm, with the existing 20 cm snap and 2 cm skin.

Each kind bakes its own mesh using cylinder clearance, full rest height and a
15 cm climb limit. This keeps larger kinds from removing human passages. The
shared follower uses the same radius for mixed avoidance; door envelopes use
the existing door swing hold policy. Creature turns select the authored walk
clip, with no human foot planting. The demo exposes yard-wolf setup and clip
mapping without changing existing scenarios. SPEC and README describe the APIs.

Validation: all five production physics regressions (including the final
width/offset sweep), both navigation regressions, the real yard-wolf bounds and
clip test, and the unchanged original human walk pin passed. Save tests
compare every tick of walking and active-turn continuation after serialization
and a rebuilt physics world, plus identical repeated serialized traces.
The initial ramp endpoint assertion failed because a running creature walked
past the finite ramp; it now measures peak traversal height. The initial turn
assertion exposed a camera mode transition in test setup; setup now enters
third person before requesting a turn. A no-default-features demo test attempt
failed on an existing stairs.rs reference to client-gated walk; default features
pass. No scenario, golden, pin, reference dump, version or dependency was changed.

WPO verification passed and set status to review: workspace lint, formatting,
scoped clippy and ownership checks passed. Its log omitted `make test` despite
the Verify block, so `make test` was run directly: every workspace target and
documentation test passed, including all existing goldens, pins, legacy saves,
and dumps. `make build` passed (release compilation 59.14 seconds).
The full test run includes multi-minute existing stair and headless cases;
no repeated full run is needed for review unless a finding warrants it.
