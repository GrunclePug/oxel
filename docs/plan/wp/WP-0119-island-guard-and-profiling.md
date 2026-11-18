---
id: WP-0119
title: Steady the island tour's guard and profile the path to 40 ms
milestone: M5
lane: world
status: todo
depends_on: [WP-0118]
builder: code-hard
reviewer: review
owns: [crates/oxel-render/**, games/demo/tests/island_profile.rs, games/demo/tools/**, games/demo/Makefile, SPEC.md, docs/performance.md]
delegate: none
mode: single
skills: []
---

## Goal
The moving island's lavapipe guard is stable against normal run-to-run variance and confirmed on current master. Profiling then names where the remaining time goes, so the 40 ms goal has a measured path or a measured reason why not.

## Context
- **Decided with Sol, 2026-11-18,** after WP-0118 (report-only):
  - Combining the foliage draws saved about 1.3 ms against the 9 ms needed and was reverted.
  - The same master code measured 48.62 and 49.03 ms on 2026-11-17, then 49.96 and 50.14 ms in WP-0118's window. 50.14 ms is over WP-0061's 50.0 ms per-replay guard. That spread of about 1.5 ms is host and run variance, and the 50.0 guard (0.97 ms of headroom) is too tight.
  - Read WP-0061's and WP-0118's Handoffs and `docs/performance.md` (island sections) first.
- **The guard:** raise the SPEC 2 moving-island exception to **52.0 ms** per complete 1,201-frame lavapipe replay, as provisional headroom: 1.86 ms above the slowest observed replay, against a 1.52 ms spread.
  - Each replay must pass on its own unadjusted mean, including the cold frame, with no pooling and no deductions.
  - Record the 50.14 ms replay as a failure under the old 50.0 guard, with its cause unresolved.
  - Gallery at most 40 ms and paired foliage overhead at most 15 ms are unchanged.
  - 40 ms stays SPEC 2's goal.
- **Confirmation:** confirm master with the normal acceptance sequence in a fresh coordinator-reserved quiet window, using the same preflight and paired alternating-run rules as WP-0061 and WP-0118.
- **Profiling first:** start by isolating water shading and scene-copy costs on the outbound sprint. Advance an optimization candidate only when measurements show a credible path to recovering about 10 ms. Don't repeat the foliage-fusion experiment.
- **From WP-0118's review (2026-11-18):**
  - SPEC 2 (around line 46) still says WP-0118 owns the foliage-fusion experiment and closing the 40 ms gap. Update that wording to name this WP when raising the guard.
  - Any comparison driver here should record, per replay, which variant ran (for example the switch state) in that replay's saved files.
- **Removing the exception:** do so only when every valid complete acceptance replay meets 40.0 ms, with the existing visual, stability and exact-dump checks passing.

## Deliverables
- SPEC 2, the guard and its tests at 52.0 ms; the 50.14 ms failure recorded; master confirmed in a quiet window; a per-pass profile of water shading and scene copies; a candidate only if the evidence supports one.

## Steps
- [ ] Raise the guard and its boundary tests to 52.0 ms, update SPEC 2 and `docs/performance.md`, and record the 50.14 ms failure.
- [ ] In a reserved quiet window, confirm master with the normal acceptance sequence. Every replay must be at or under 52.0 ms.
- [ ] Profile water shading and scene-copy costs on the outbound sprint, with paired replays and per-pass timings.
- [ ] Only if a candidate shows a credible path to about 10 ms, prototype it behind a switch with image and dump parity. Otherwise report the profile and stop.

## Acceptance criteria
1. SPEC 2, the guard, its boundary tests and `docs/performance.md` state the 52.0 ms per-replay limit, with 40 ms as the goal. The 50.14 ms failure is recorded.
2. Every complete acceptance replay of current master in a reserved quiet window is at or under 52.0 ms (unadjusted, background recorded).
3. A per-pass profile of water shading and scene copies on the outbound sprint is recorded. Any candidate kept meets 40 ms with images and dumps unchanged; otherwise none is kept.
4. `make lint` and `make test` pass.

## Verify
```
make lint
make test
```

## Out of scope
- Changing the look, resolution, draw distances or stability targets; the foliage-fusion candidate (rejected by WP-0118).

## Progress log

## Review

## Try it

## Handoff
