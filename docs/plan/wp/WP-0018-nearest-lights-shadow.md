---
id: WP-0018
title: Give shadow slots to the nearest lights
milestone: M2
lane: m2
status: todo
depends_on: [WP-0017]
builder: code
reviewer: review
owns: [crates/oxel-render/**, games/demo/tests/**, docs/demo.png, SPEC.md]
delegate: none
mode: single
skills: []
---

## Goal
When more shadowed lights are in a frame than there are shadow slots (`MAX_SHADOWS`, 4), the slots go to the lights nearest the camera, without shadows popping on and off as the player moves, so a carried light never costs a nearby torch its shadow.

## Context
- Today `crates/oxel-render/src/renderer.rs` (the light loop, about line 747) gives the slots to the first four shadowed lights in snapshot order (`light.shadows && shadow_lights.len() < MAX_SHADOWS`). Found in barrow: the carried lantern is spawned before the chamber's four torches, so it takes a slot and the fourth torch, beside the player, lights without shadows while torches far away keep theirs.
- Pick by distance from the eye to the light's snapped position (ties by key, so the order is deterministic). To avoid popping, keep render-side state across frames the way `light_state` keeps snapped positions: a light holding a slot keeps it until another shadowed light is nearer by a margin (pick it, e.g. 1 m, and say why). Shadow-map caching (signatures per slot, `crates/oxel-render/src/shadow.rs`) must keep working: a light that keeps its slot is not redrawn; a slot handed to another light is.
- Rendering never feeds back into the simulation; this is render state only. A headless run renders each frame from its snapshot in order, so the choice is deterministic across runs.
- Document the rule in SPEC 7.5 (which today says only "up to four lights").
- Goldens: where a frame has more than four shadowed lights, shadows may move to nearer lights. Rewrite and look at any that change; the demo's tour and render tests may have none.

## Deliverables
- Nearest-first shadow slots with hysteresis; render tests; SPEC 7.5.

## Steps
- [ ] Rank shadowed lights by distance with a hold margin; keep caching per slot.
- [ ] Render tests; goldens; SPEC.

## Acceptance criteria
1. A render test with six shadowed lights gives the four nearest the camera their shadows (checked on the shadow-slot assignment and on a golden), whatever their order in the snapshot.
2. A test moving the camera slowly between two lights at nearly equal distance shows a slot changes hands at most once per crossing of the margin (no flicker frame to frame).
3. A light that keeps its slot is not redrawn (cache hits as before); `make crawl-tour` still meets SPEC 8.6 and its numbers are in the Handoff.
4. `make lint` and `make test` pass.

## Verify
```
cargo test -p oxel-render
cargo test -p oxel-demo
```

## Out of scope
- More than four slots, soft shadows, per-light priorities set by the game.

## Progress log

## Review

## Try it

## Handoff
