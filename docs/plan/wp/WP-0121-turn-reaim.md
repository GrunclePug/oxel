---
id: WP-0121
title: Re-aim a stepping turn the short way and drop no-op turns
milestone: M4
lane: bodies
status: todo
depends_on: [WP-0120]
builder: code-hard
reviewer: review
owns: [crates/oxel-physics/src/walker.rs, crates/oxel-physics/tests/**, games/demo/tests/**, SPEC.md, docs/**]
delegate: none
mode: single
skills: []
---

## Goal
A walker whose turn is re-aimed mid-way to a heading still ahead turns the short way to it. A request that cancels out a pending reversal doesn't start a pointless full-length step pair.

## Context
- Non-blocking findings from WP-0120's review (2026-11-18). Read WP-0120's Handoff and SPEC's "Turning in place" text first.
- **R2-F1 (overshoot):** re-aiming partway through a turn to a heading still ahead makes the walker go past it and turn back. From 45 degrees into a 0→90-degree pair, a request for 60 degrees travels 120 degrees instead of 15, because other targets "queue for the next pair". SPEC documents this, but it reads as unresponsive. Short, responsive turns are exactly what a game using the engine asked for.
- **R2-F2 (no-op pair):** SPEC says the 45-degree threshold applies to requests before the first step, but a pending reversal skips it. Reversing and then re-aiming back to the current heading makes the walker step in place for a full pair.
- **Wanted behaviour:**
  - A mid-pair request ahead in the pair's direction and within its remaining angle shortens or retargets the current pair, so the walker stops at the new heading.
  - A request beyond the pair's end still chains.
  - A request that leaves less than the threshold to turn, and has no turn in progress to finish, starts no pair, or clears the pending one.
  - Keep WP-0120's reversal rule, planted feet, easing, `turn_ticks` scaling and `Walker::is_turning()` semantics, and update SPEC to match.
- The demo's default 60-tick turns and their pinned dumps (`games/demo/tests/headless.rs`, `grounding_turns_repeat_in_fresh_processes`) should stay unchanged, because the demo doesn't re-aim mid-turn. If they must change, say why and update the pinned hashes.

## Deliverables
- Short-way re-aim and no-op suppression, with tests and SPEC text.

## Steps
- [ ] Implement the short-way retarget within the current pair, and suppress no-op pairs.
- [ ] Test re-aims ahead (inside and beyond the pair), reversal followed by re-aim back, and requests under the threshold, at 10, 15 and 60 ticks per quarter. Check for no heading or foot pop and the exact final heading.
- [ ] Update SPEC "Turning in place" and docs; run format, lint and workspace tests.

## Acceptance criteria
1. From 45 degrees into a 0→90-degree pair, a request for 60 degrees ends at 60 degrees, travelling about 15 more degrees, with no pop (test).
2. Reversing and then re-aiming back to the current heading starts no full-length pair; the walker settles without stepping in place (test).
3. WP-0120's tests still pass, and the demo's dumps, goldens and pinned turn hashes are unchanged, or any change is named and explained.
4. `make lint` and `make test` pass.

## Verify
```
make lint
make test
```

## Out of scope
- Turning while walking; new animations.

## Progress log

## Review

## Try it

## Handoff
