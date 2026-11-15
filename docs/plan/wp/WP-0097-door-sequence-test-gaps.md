---
id: WP-0097
title: Cover auto-close, the reverse crossing and a real reload in the door tests
milestone: M4
lane: life
status: todo
depends_on: [WP-0090]
builder: code
reviewer: review
owns: [crates/oxel-nav/src/door.rs, crates/oxel-nav/tests/**, docs/**]
delegate: none
mode: single
skills: []
---

## Goal
The interrupted-door tests from WP-0090 cover every case its criteria name: a door closed by `auto_close`, crossings in both directions, and a save that rebuilds physics from the saved door as a real load does.

## Context
- Follows WP-0090 (keep a resident moving when a door closes on her), whose review left three non-blocking test gaps in `crates/oxel-nav/src/door.rs`. Read its merged code and Handoff. Tests only; no behaviour change is expected (if a gap exposes a bug, fix it and say so in the Handoff).
- **R1-F2 (around 268), auto-close:** the matrix closes the door only by toggling it (another actor). `auto_close` reaches `Closing` through `Door::step`; a scratch scenario with `door.auto_close = Some(20)` failed before WP-0090's fix and passed after, but no test pins it. Add an auto-close scenario, with the interruption detected when the state becomes `Closing`.
- **R1-F3 (around 229), direction:** every interrupted sequence runs from OUTSIDE to INSIDE, where the leaf swings away from her on the approach side. The reverse crossing, where the leaf swings into her approach side, takes the in-swing and before-swing branches. Run the matrix in both directions, as `resident_door_case` does.
- **R1-F4 (around 296), reload:** the save check runs the expected and actual branches against the same `Physics`, so it proves the NPC state continues exactly but not a full save and load. Rebuild a fresh `Physics` with `set_door` from the saved door for the reloaded branch, as `load` does.

## Deliverables
- The three test additions.

## Steps
- [ ] Auto-close scenario.
- [ ] Both crossing directions.
- [ ] Reload with a rebuilt `Physics`.

## Acceptance criteria
1. The interrupted-door matrix includes an `auto_close` scenario and runs in both crossing directions, all passing with both fallbacks.
2. The save check rebuilds physics from the saved door and continues identically.
3. Existing navigation tests, demo pins and goldens are unchanged. `make lint` and `make test` pass.

## Verify
```
cargo test -p oxel-nav
make lint
make test
```

## Out of scope
- New door behaviour.

## Progress log

## Review

## Try it

## Handoff
