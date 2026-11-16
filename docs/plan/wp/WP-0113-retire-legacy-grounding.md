---
id: WP-0113
title: Retire the legacy grounding runtime state and keep older saves loadable
milestone: M4
lane: bodies
status: todo
depends_on: [WP-0088]
builder: code
reviewer: review
owns: [crates/oxel-anim/**, crates/oxel-core/src/anim_state.rs, crates/oxel-core/tests/grounding_policy.rs, crates/oxel-physics/src/walker.rs, crates/oxel-physics/tests/**, games/demo/build.rs, games/demo/Cargo.toml, games/demo/src/lib.rs, games/demo/src/island.rs, games/demo/tests/**, SPEC.md, docs/legacy-grounding.md]
delegate: none
mode: single
skills: []
---

## Goal
The planner-era grounding types, policy and metric bake leave the runtime, the demo and its saves. They live on only as test-support reference code, and saves written before the change still load and continue exactly.

## Context
- Split out of WP-0088 on 2026-11-15. The legacy cleanup needed `crates/oxel-core/tests/grounding_policy.rs`, which WP-0088 didn't own. This is WP-0057 review 5's R5-F1.
- **What moves:** the planner-era legacy types, metric bake and policy:
  - `crates/oxel-core/src/anim_state.rs` around 53 (`GroundingPolicy` and related);
  - `crates/oxel-physics/src/walker.rs` 143-148, 209-224, 428-436, 523-526;
  - `games/demo/build.rs` 48-57;
  - `games/demo/src/lib.rs` 502 and 1293-1312;
  - `games/demo/src/island.rs` 179-257.

  They move into the test-support reference (`crates/oxel-physics/tests/support/`), together with their tests, including `crates/oxel-core/tests/grounding_policy.rs`. They leave `DemoSave` and the island, and the numeric `ground_mode` becomes an enum. Line numbers are as of WP-0088's base; re-locate them after WP-0088 merges.
- **What must not change:**
  - planner algorithms and bounds;
  - the sole and leg-reach data WP-0088 bakes.

  The obsolete `MOTION` declaration may disappear here. Don't replace WP-0088's original output fingerprint to hide changed geometry.
- **SPEC wording (WP-0088 review note):** SPEC 5.15 (around line 460) could name `oxel_anim::bake_sole_tracks` as the engine entry point for the sole and leg-reach bake. Add it while touching SPEC here.
- **Second walking body (WP-0088 review R1-F1, open):** `games/demo/build.rs` writes one `SOLES`, `MOTION` and `STAIRS` table per name in `WALKING_BODIES`, so adding a second walking body would emit colliding items. Since this WP retires `MOTION`, key the remaining tables by body, for example one module or one map entry per body, and add a build test with many bodies. A game using the engine (2026-11-16) has seven walking humanoid bodies (a player, five residents and an enemy) and will adopt `bake_sole_tracks` once this lands. Test with seven bodies of different sizes, check each table belongs to its own body, and keep the demo's single-body output byte-identical.
- **Saves:** older saves, including numeric ground modes and the retired fields, must still load, with retired fields ignored or defaulted.

## Deliverables
- Legacy runtime state retired to test support; `ground_mode` an enum; older saves load; `docs/legacy-grounding.md` with the evidence.

## Steps
- [ ] Move the legacy types, policy, metric bake and their tests (including `grounding_policy.rs`) into the physics test-support reference.
- [ ] Remove their runtime, demo and save plumbing; make `ground_mode` an enum.
- [ ] Add tests that load older saves (numeric ground modes, retired fields) and continue identically after save and reload.
- [ ] Confirm the sole and leg-reach data are byte-identical; run format, lint and workspace tests.

## Acceptance criteria
1. No legacy grounding type, policy or metric bake remains in the runtime crates, the demo's library or its saves. The reference copies and their tests live under `crates/oxel-physics/tests/support/`.
2. `ground_mode` is an enum. Saves written before this WP, with numeric ground modes and the retired fields, load, and save-then-reload continues exactly.
3. The baked sole and leg-reach data are byte-identical, and planner algorithms and bounds are unchanged.
4. The generated sole, reach and stair tables are keyed per body. A build test with seven walking bodies of different sizes produces each body's own tables without collisions, and the demo's single-body output stays byte-identical.
5. `make lint` and `make test` pass.

## Verify
```
make lint
make test
```

## Out of scope
- Any change to the grounding planner, its bounds or the exact planner (WP-0106).

## Progress log

## Review

## Try it

## Handoff
