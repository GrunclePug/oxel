---
id: WP-0106
title: Revisit the exact grounding planner off the critical path
milestone: M5
lane: bodies
status: todo
depends_on: [WP-0105, WP-0058, WP-0082]
builder: frontier
reviewer: review
owns: [crates/oxel-physics/src/walker.rs, crates/oxel-physics/tests/**, crates/oxel-anim/**, games/demo/tests/**, SPEC.md, docs/**]
delegate: none
mode: single
skills: []
---

## Goal
Decide, with measurements, whether the exact contact planner WP-0057 developed can replace conventional grounding for the player and the nearest walkers within the tick budget, and if it can, ship it behind the same interface.

## Context
- WP-0057 developed an exact causal contact planner whose accuracy holds at every body size (an exact-rig reference passes every bound over the full recording, and all 660 cancellation cases pass with unrestricted work, peaking at 372 work units), but it couldn't meet its budgets in bounded rounds, so WP-0057 landed conventional grounding instead (decided with Sol, 2026-11-14). Read WP-0057's Handoff, rejected-design evidence and preserved tests (`crates/oxel-physics/tests/support/`) first.
- This WP is deliberately off the game's critical path (after jumping and stairs). Bounded: at most two rounds; if the planner can't meet the tick budget and every accuracy bound by then, record the measurements and close it.
- **Rejected stair solves (WP-0082 review 1):** the demo's stair mode treats a rejected solve from `probe_stair_ground` as a hard gameplay precondition and aborts. State, and implement in the engine's API, what a game does instead: fall back to conventional grounding for that walker (or hold the last good contacts) and keep walking, never abort; update the demo so games don't copy the abort.
- Keep conventional grounding as the default; the planner, if it lands, is selected per walker (player and nearest N), deterministic and save-safe.

**Notes from WP-0082 and WP-0105 reviews (2026-11-15).**
- **Execution budget:** it must cover the worst single-tick searches, not just the p95 cost. WP-0082 measured `Walker::prepare_stair_ground` phase trials plus the recovery re-plan in `probe` taking 20–38 s in a single tick.
- **Smoothness:** the flat-ground gate in `walker.rs` (around the turn reserve) multiplies the smoothly ramped reserve by a step function of terrain. A turn on flat ground that is cancelled into walking onto uneven support can raise lowering by up to 3 cm × scale in one tick, because the reserve reaches lowering through `.max(required + reserve)` and the transition `.max(reach)`, not the ±1.5 cm easing clamp. It's unreproduced; no recording covers it. Ease the reserve change, or latch `terrain` for the transition.
- **Cost:** residents and hostiles call `probe_animation_ground` with `work_limit: u32::MAX` every tick, at any distance, outside the player's grounding budget. Grounding cost grows with headcount; a distance-based detail policy is open (SPEC defers it).

## Deliverables
- A measured go/no-go, and the planner behind the grounding interface if it's a go.

## Steps
- [ ] Re-measure the preserved planner against today's grounding interface and budgets.
- [ ] Go: integrate per walker with selection, saves and tests. No-go: record why and close.

## Acceptance criteria
0. A sweep of release frames and release lengths at each body height (stairs and slopes) measures the grounding bounds themselves, not only test exit status, for both the planner and conventional grounding (WP-0082 review 2: a fixed-timing test only bounds the timings it was written for).
1. The Handoff gives the planner's accuracy and tick cost against conventional grounding on the same fixtures, with a go/no-go.
2. If go: planned walkers meet WP-0057's original bounds within the tick budget, others unchanged, saves continue exactly; `make lint` and `make test` pass.

## Verify
```
make lint
make test
```

## Out of scope
- Changing conventional grounding's behaviour.

## Progress log

## Review

## Try it

## Handoff
