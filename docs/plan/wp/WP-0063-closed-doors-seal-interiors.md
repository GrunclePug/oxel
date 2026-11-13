---
id: WP-0063
title: Let a closed door seal its doorway's light and air
milestone: M4
lane: life
status: todo
depends_on: [WP-0067]
builder: code
reviewer: review
owns: [crates/oxel-core/src/interior.rs, crates/oxel-core/src/door.rs, crates/oxel-core/tests/**, games/demo/src/village.rs, games/demo/src/lib.rs, games/demo/tests/**, SPEC.md, docs/**]
delegate: none
mode: single
skills: []
---

## Goal
Standing outside a closed door, a character sees the outdoors unchanged; standing inside a closed room, she sees the room unchanged. The blend between indoor and outdoor light and air across a doorway follows how far its door is open, so it grows as the door swings open and shrinks as it closes, and never jumps.

## Context
- SPEC 5.22 (doors and interiors). `InteriorSpace::weight` (`crates/oxel-core/src/interior.rs`) eases from 0 at `blend` outside a doorway's threshold through 0.5 on it to 1 at `blend` inside, whatever the state of a door in that doorway. So with a closed door, a point 1 m outside already gets weight 0.38 (blend 2 m), and the room's ambient, fog and lamp scale reach through a shut door. A game found this on its first enterable house (reported 2026-11-12).
- **The fix.** Let a `Doorway` know its door: an optional door entity key, or a way for `Indoors::at` to look up the `Door` whose leaf spans the doorway. Its openness (the eased `open`, 0 to 1) scales the doorway's band: closed, the doorway behaves like wall (base value on each side); fully open, today's band unchanged; in between, a continuous mix. Choose how (scale the band's influence by openness, or blend between the walled and open weights) and say why. A doorway with no door (an open arch, the demo hall's stair exit) keeps today's behaviour exactly.
- **Continuity.** The weight at a fixed point must change smoothly as the door swings (no step larger than the door's own per-tick change allows), and smoothly as she walks through an open doorway, as today.
- **Saves and dumps.** Nothing new to save if the weight is derived from the saved `Door`; check and say so. Dumps keep `Indoors` as today.

## Deliverables
- Door-aware doorway weights in `oxel-core`, the demo's cottage wired to it, tests, SPEC 5.22.

## Steps
- [ ] Link doorways to their doors; scale the band by openness.
- [ ] Wire the demo cottage; check the village goldens.
- [ ] Tests; SPEC 5.22.

## Acceptance criteria
1. Unit tests: with the door closed, the weight is 0 at every point outside the box and 1 at every point inside, across the doorway band; fully open, it equals today's weight at every sampled point; a doorless doorway is unchanged.
2. At a fixed point in the band, the weight changes monotonically and smoothly as the door opens over its swing (a test bounds the per-tick step).
3. The demo village's door-and-interior run still renders without a visible jump across the threshold (the existing frame-to-frame check passes). Any changed village golden is named in the Handoff with why, and was inspected (the closed-door frames from outside should now show no indoor tint).
4. `make lint` and `make test` pass.

## Verify
```
cargo test -p oxel-core
cargo test -p oxel-demo
make lint
```

## Out of scope
- Sound through doors, windows as openings, any game's content.

## Progress log

## Review

## Try it

## Handoff
