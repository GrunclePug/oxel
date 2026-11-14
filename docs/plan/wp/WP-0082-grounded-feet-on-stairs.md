---
id: WP-0082
title: Plant characters' feet on stairs without a pop
milestone: M4
lane: bodies
status: todo
depends_on: [WP-0057]
builder: frontier
reviewer: review
owns: [crates/oxel-anim/**, crates/oxel-core/src/anim_state.rs, crates/oxel-core/src/snapshot.rs, crates/oxel-core/tests/**, crates/oxel-render/src/**, crates/oxel-render/tests/**, crates/oxel-physics/src/walker.rs, crates/oxel-physics/tests/**, crates/oxel-tool/src/**, games/demo/**, SPEC.md, README.md, docs/**]
delegate: none
mode: single
skills: []
---

## Goal
A character standing on, walking up and pausing on stairs within the controller's step height keeps each planted foot on the tread under it, and the leg correction never snaps as a foot lifts over a step edge or lands, at every body size.

## Context
- Split from WP-0057 (leg IK, slopes, turning in place) on 2026-11-13 with the owner's approval. Read WP-0057's merged code, Handoff, Review and Re-evaluation notes, and `docs/grounding-trajectory.md` first: WP-0057 ran the stair work for several rounds and its findings are recorded there.
- **What is known.** WP-0057's runtime path failed review finding R1-F1 on stairs: the correction (grounded pose minus clip pose) of `calf_r` jumped 0.1628 m in one tick at 2.1 m (tick 345, a foot landing), against a 3 cm bound. A CPU-only spike then found admissible offline trajectories for all three sizes (normal stairs: 0.0296 m sole error, 0.0298 m correction; tall: 0.0295 m and 0.0295 m, with right stances on a higher tread), using discrete tread choice per stance and a constrained solve. Several causal planners built from it (one-tick endpoint and reach control, landing-policy grids, baked compression, predictive rollouts) failed the real posed-bone checks; the spike's document lists each with its first violated constraint. Don't repeat those.
- **What's missing** is a causal runtime planner: simulation-owned contact state from baked geometry and physics probes, no access to future input, no bone evaluation in the simulation, and the renderer still a function of the snapshot alone (SPEC 5.15). Start from the tread choice per stance and the landing deadlines the offline trajectories needed.
- Keep WP-0057's bounds unchanged: 3 cm planted sole, 3 cm per-tick correction motion, 15 cm absolute motion per tick, at 1.4, 1.8 and 2.1 m. If no causal planner meets them, report the conflicting constraints with measurements and stop; don't loosen a bound without the owner's approval.

## Deliverables
- The causal stair planner and its contact data; the hall stairs walk with a pause and restart as a demo script with goldens; SPEC 5.15 if the contact data changes.

## Steps
- [ ] Reproduce WP-0057's stair failure on the merged runtime path.
- [ ] Causal planner from the offline trajectories' tread choices and landing deadlines.
- [ ] All three sizes pass every bound over the full stair script; demo script and goldens; look at every shot.

## Acceptance criteria
1. On the hall's stairs, standing, walking, pausing and restarting, each planted foot's sole stays within 3 cm of the tread under it at 1.4, 1.8 and 2.1 m (headless test on the runtime path).
2. Over that script no bone's correction changes by more than 3 cm between consecutive ticks and no posed bone moves more than 15 cm, including at step edges and landings.
3. WP-0057's slope and turning tests, flat goldens and pinned dumps are unchanged; any changed golden is named in the Handoff with why, and was inspected.
4. Run and replay are deterministic (dumps identical across two runs and a fresh process). `make lint` and `make test` pass.

## Verify
```
make lint
make test
```

## Out of scope
- Jumping and climbing (WP-0058), ladders, slopes (WP-0057).

## Progress log

## Review

## Try it

## Handoff
