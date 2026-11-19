---
id: WP-0126
title: Start anchored turns from fresh soles when the last ground pose is stale
milestone: M4
lane: bodies
status: todo
depends_on: [WP-0125]
builder: code-hard
reviewer: review
owns: [crates/oxel-physics/src/walker.rs, crates/oxel-physics/tests/**, games/demo/tests/**, SPEC.md, docs/**]
delegate: none
mode: single
skills: []
---

## Goal
An anchored stepping turn never starts its feet from a stale ground pose: after a teleport, a load or a long gap in grounding, it starts from soles near the body.

## Context
- Reported 2026-11-18 by a game using the engine (from its review of fast departure turns with `turn_ticks` below the default).
- **The problem:** the anchored turn path (custom durations, retargets and chained pairs; `TurnState::anchored`, `crates/oxel-physics/src/walker.rs` around 345, 405 and 747-752) seeds the feet from the last published ground contacts ("the last published contacts"). It doesn't check that those soles are anywhere near `body.feet`. If the walker was teleported, loaded or not grounded for a while, the previous pose's soles can be far from the body, and the turn starts from stale foot positions.
- **The hardening:** when the previous pose's soles are further than a small, stated distance from where the body's authored soles would be, ignore them and fall back to the authored soles, as a walker with no previous pose does. Pick and justify the distance, for example a fraction of leg length or about 0.25 m at default scale. Scale it with body size.
- **Unchanged:** normal turns, where the previous pose is fresh, are unaffected. The demo's dumps and the pinned turn hashes (`games/demo/tests/headless.rs`) stay byte-identical. WP-0120 to WP-0125's guarantees stay.

## Deliverables
- A staleness check with a stated threshold, tests, and a SPEC note.

## Steps
- [ ] Add the staleness check and fall back to authored soles beyond the threshold.
- [ ] Test a teleport followed by an immediate fast turn, a load followed by a turn, and a turn after a long airborne or ungrounded gap. Feet must start near the body with no pop; a normal turn must be unchanged.
- [ ] Update SPEC "Turning in place"; confirm the pinned dumps; run format, lint and workspace tests.

## Acceptance criteria
1. After a teleport, a load or a long grounding gap, an anchored turn's first foot positions are within the stated distance of the body's authored soles (tests).
2. Turns with a fresh previous pose behave exactly as before, and the pinned turn dumps and demo dumps are unchanged.
3. `make lint` and `make test` pass.

## Verify
```
make lint
make test
```

## Out of scope
- Other grounding paths beyond the anchored turn seed.

## Progress log

## Review

## Try it

## Handoff
