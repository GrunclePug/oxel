---
id: WP-0061
title: Bring the moving island tour within the 40 ms frame budget
milestone: M3
lane: world
status: todo
depends_on: [WP-0041, WP-0042, WP-0062, WP-0071, WP-0095]
builder: code-hard
reviewer: review
owns: [crates/oxel-render/**, crates/oxel-terrain/**, games/demo/Makefile, games/demo/tools/**, games/demo/tests/**, SPEC.md, docs/performance.md, docs/stability.md]
delegate: none
mode: single
skills: []
---

## Goal
The demo's 1,200-tick moving island tour, with foliage and water, renders on lavapipe at 384x216 within the 40 ms mean frame budget of SPEC 2, like the gallery tour already does, without giving up pixel stability or the look.

## Context
- SPEC 2 (headless budget: 40 ms mean frame on lavapipe), SPEC 7.11 (terrain shadow caster levels), SPEC 8.6 (rotation targets), `docs/performance.md` ("Forest foliage measurement (WP-0041)").
- **Why this WP exists.** The owner's WP-0041 decision (2026-11-11): foliage's own criterion became "adds at most 15 ms over the bare island tour, and the gallery tour holds 40 ms", and a separate WP brings the island tour itself to 40 ms. In WP-0041's exclusive-window run the island tour measured 47.091 ms with foliage and 41.292 ms without it (GPU shadows about 11 ms, world about 32 ms, composite 2 ms), so even the bare island misses the budget. WP-0042 adds water to the same tour; measure with it.
- **Find the cost first.** Profile the tour per pass (shadows, world, composite) and per frame over the route, and name where the time goes (terrain patches, far terrain, foliage near meshes and impostors, water, shadow cascades, culling on the CPU) before changing anything. Record the breakdown in `docs/performance.md`.
- **Allowed levers**, in rough order of preference: culling and batching that change no pixels; cheaper far terrain and impostor work at distances where the canvas can't show the difference; cascade and caster tuning within SPEC 7.11's levels. Anything that changes a golden must be inspected and named in the Handoff. Lowering the canvas resolution, the view distance, the 40 ms budget or the SPEC 8.6 targets changes the spec: stop and ask.
- **Measuring.** Timings are only valid on a quiet machine. The tour guard (`make -C games/demo foliage-tour`) compares against the bare island and the gallery; extend it (or add a target) so it also holds the island tour with foliage to 40 ms. Run timing checks serially, never alongside other render jobs, and report the machine's load average next to every number. If the machine is loaded, say so and stop timing: the coordinator reserves a quiet window.

## Deliverables
- A per-pass cost breakdown of the island tour in `docs/performance.md`.
- The optimizations, with tests where they change behaviour.
- The tour guard holding the island tour to 40 ms, alongside WP-0041's overhead and gallery limits.

## Steps
- [ ] Profile the island tour per pass and over the route; record the breakdown.
- [ ] Optimize the largest costs with the allowed levers; keep goldens unchanged where possible.
- [ ] Extend the guard; measure quietly; record the numbers and load.
- [ ] SPEC 2 and `docs/performance.md` updates.

## Acceptance criteria
1. On a quiet machine, the moving island tour with foliage and water has a mean frame time of at most 40 ms on lavapipe at 384x216, measured by the guard; the gallery tour still holds 40 ms and foliage still adds at most 15 ms.
2. SPEC 8.6 rotation targets still hold on the terrain and forest reports; dumps are unchanged (rendering never feeds back).
3. Every changed golden is named in the Handoff with why, and was inspected.
4. `docs/performance.md` records the breakdown before and after, with the load average of each run.
5. `make lint` and `make test` pass.

## Verify
```
make lint
make test
make -C games/demo foliage-tour
```

## Out of scope
- Raising the budget or lowering the canvas, view distance or stability targets (spec changes: ask).
- Weather (WP-0043) and its cost.

## Progress log

## Review

## Try it

## Handoff
