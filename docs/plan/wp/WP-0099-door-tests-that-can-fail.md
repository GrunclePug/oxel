---
id: WP-0099
title: Make two door-sequence checks able to fail
milestone: M4
lane: life
status: todo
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
- [ ] R1-F1: count only auto-close interruptions; show it fails with auto-close off.
- [ ] R1-F2: off-mesh point near a wall; assert the approach lands inside the house.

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

## Review

## Try it

## Handoff
