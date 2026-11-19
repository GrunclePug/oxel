---
id: WP-0127
title: Profile inside the water pass on the island's outbound sprint
milestone: M5
lane: world
status: todo
depends_on: [WP-0119]
builder: code-hard
reviewer: review
owns: [crates/oxel-render/**, games/demo/tests/island_profile.rs, games/demo/tools/**, games/demo/Makefile, SPEC.md, docs/performance.md]
delegate: none
mode: single
skills: []
---

## Goal
Know what inside the water pass costs the island tour's water time on lavapipe, so a change that closes the gap to 40 ms can be chosen from measurements, or the 52 ms exception can be justified as permanent.

## Context
- From WP-0119's review (2026-11-18). Read WP-0119's Handoff and `docs/performance.md` (WP-0119 water section) first.
- **What WP-0119 measured:** the outbound-sprint water draws cost 20.0 and 19.9 ms per frame, and 12.1 ms over the full route, against a gap of about 10 ms to 40 ms. Scene copies cost about 0.37 ms. Water is the only measured cost larger than the gap, but nobody has measured what inside the pass costs that time.
- **Profile inside the water pass on the outbound sprint (ticks 10–479):**
  - vertex against fragment work, for example by measuring with a trivial fragment shader against the full one, and with a reduced vertex mesh;
  - drawn patch, quadrant and apron counts per frame;
  - overdraw (fragments shaded per screen pixel).

  Use the existing paired, alternating replay driver and per-replay preflights, and record which variant ran in each replay. Image-changing variants are diagnostics only and are never kept.
- **Only if** the profile shows an image-preserving change that credibly recovers about 10 ms: prototype it behind a switch with image and dump parity. Otherwise report the breakdown and stop.
- **Also fix (from WP-0119's review):**
  - `games/demo/tools/quiet_profile.py` hard-codes dated cooldown rules. Take the window's start and expiry, and the cooldown policy, as arguments, so the next window needs no code edit.
  - `games/demo/tools/check_foliage_evidence.py` checks the archived WP-0061 record against the current 52 ms limit. Check each archived record against the limit it was accepted under (50.0 ms for WP-0061).
  - Every timed replay must come from a committed driver or make target, never an uncommitted script in `target/`.
- **Quiet timing:** this needs a coordinator-reserved quiet window, overnight, with barrow paused, under the same preflight and cooldown rules as WP-0119.

## Deliverables
- A per-component breakdown of the water pass on the sprint, the profiler fixes above, and a candidate only if the evidence supports one.

## Steps
- [ ] Make `quiet_profile.py` take the window and policy as arguments, and check archived records against their own limits.
- [ ] Add committed diagnostic variants for the water pass (vertex, fragment, patch and quadrant counts, overdraw) to the replay driver, with the variant recorded per replay.
- [ ] In a reserved quiet window, run paired alternating sprint replays for each variant and record the breakdown in `docs/performance.md`.
- [ ] Only if a credible image-preserving candidate appears, prototype it behind a switch with parity; otherwise stop. Run format, lint and workspace tests.

## Acceptance criteria
1. `docs/performance.md` records the water pass's cost split (vertex against fragment work, drawn counts, overdraw) on the outbound sprint from committed, reproducible replays.
2. The profiler takes the window and policy as arguments, and archived evidence is checked against its own accepted limit.
3. Any kept change preserves images and dumps and is measured. Otherwise none is kept, and the report says what would be needed.
4. `make lint` and `make test` pass.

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
