---
id: WP-0118
title: Close the island tour's remaining gap to the 40 ms lavapipe budget
milestone: M5
lane: world
status: todo
depends_on: [WP-0061]
builder: code-hard
reviewer: review
owns: [crates/oxel-render/**, games/demo/tests/island_profile.rs, games/demo/tools/**, games/demo/Makefile, SPEC.md, docs/performance.md]
delegate: none
mode: single
skills: []
---

## Goal
The moving island tour on lavapipe meets SPEC 2's 40 ms mean frame time per complete replay, so WP-0061's 50 ms exception can be removed.

## Context
- Follows WP-0061, which was accepted on 2026-11-17 under a narrow SPEC 2 exception (decided with Sol): the island is capped at 50.0 ms per complete replay, and 40 ms stays the goal.
  - **Retained changes:** CPU instance rejection, conservative terrain-shadow culling and static sun caching.
  - **Measured:** complete 1,201-frame replays at 48.623 and 49.033 ms, of which world 36.7–37.0, shadows 7.1, composite 2.4 and CPU prepare 1.4. That is a gap of about 9 ms. Read WP-0061's Handoff and `docs/performance.md` (the island section) first.
- **The candidate:** WP-0061's builder proposed one combined foliage coverage-and-lit draw per batch, drawn before terrain.
  - It must preserve cutout, fade, surface locking and discard-aware depth semantics.
  - It targets the roughly 12.4 ms instrumented coverage stage, but must save at least 9.0 ms net in normal profiling. Added overdraw or changed depth ties could defeat it.
  - gprofng sampling was about 72% unresolved inside lavapipe's JIT, so no single hot shader is identified.
- **Quiet timing:** this needs a coordinator-reserved quiet window, with the same preflight and paired alternating-run rules WP-0061 used.

## Deliverables
- The combined foliage draw, measured; if it closes the gap, the exception is removed from SPEC 2 and the guard is set back to 40 ms.

## Steps
- [ ] Implement the combined foliage draw behind a reversible switch, and prove image and dump parity.
- [ ] Measure it against the WP-0061 baseline in a reserved quiet window with paired alternating complete replays.
- [ ] If every replay is at or under 40 ms, make it the default, remove the SPEC 2 exception and set the guard back to 40 ms. Otherwise remove the switch and report the measured result.

## Acceptance criteria
1. Either: every complete island replay is at or under 40.0 ms mean (unadjusted, recorded background), the exception is removed from SPEC 2 and the guard enforces 40 ms; or the experiment is reported with measurements and fully reverted, and the 50 ms exception stands.
2. Images (goldens) and dumps are unchanged, or any change is named, inspected and approved as a correctness-equivalent change.
3. `make lint` and `make test` pass.

## Verify
```
make lint
make test
```

## Out of scope
- Changing the look, resolution, draw distances or stability targets.

## Progress log

## Review

## Try it

## Handoff
