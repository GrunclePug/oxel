---
id: WP-0112
title: Snap the ledge climb to the feet grid and make landings independent of jump history
milestone: M4
lane: bodies
status: todo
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

## Deliverables
- The climb snapped to the feet grid, one landing rule for every walker, and the missing tests.

## Steps
- [ ] Snap the climb's feet through the same grid helper as other movement; add a test that a climb far from the origin and the same climb near it differ only by the offset.
- [ ] Make landing independent of jump history; test a never-jumped walker and a jumped walker falling the same distance.
- [ ] Add the wading-jump and boundary-tick tests and fix the bone-motion check's facing.
- [ ] Run format, lint and workspace tests; name any changed golden or dump.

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

## Review

## Try it

## Handoff
