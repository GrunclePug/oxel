---
id: WP-0019
title: Light the eight nearest lights
milestone: M2
lane: m2
status: todo
depends_on: [WP-0018]
builder: code
reviewer: review
owns: [crates/oxel-render/**, games/demo/tests/**, docs/demo.png, SPEC.md]
delegate: none
mode: single
skills: []
---

## Goal
A frame with more lights than the renderer draws (`MAX_LIGHTS`, 8) lights the ones that matter most to the view, nearest first, without lights popping on and off as the player moves, so a scene with many torches never drops the one beside the player.

## Context
- `crates/oxel-render/src/renderer.rs` (the light loop, about line 747) takes `frame.lights.iter().take(MAX_LIGHTS)`: the first eight in snapshot order. A ninth light beside the player gets neither light nor shadow while farther lights earlier in the snapshot keep both (WP-0018 review, R1-F1). WP-0018 then assigns the four shadow slots by distance among those eight (`oxel_render::shadow::assign_shadow_slots`, `SHADOW_HOLD` 1 m, render state kept across frames).
- Do the same one step earlier: rank every light in the snapshot by the distance from the eye to its snapped position less its radius (how far the edge of its reach is from the eye; a light whose reach covers the eye ranks first), ties by key; a light lit last frame counts as a margin nearer (pick the margin, e.g. 1 m like `SHADOW_HOLD`, and say why), so it isn't swapped out for one barely nearer. Keep the chosen set as render state, like the shadow slots. Shadow slots are then assigned among the chosen lights, as now. Say in the Handoff whether a light entering or leaving the set needs a fade, and why or why not.
- Rendering never feeds back into the simulation; frames render in snapshot order, so the choice is deterministic across runs.
- Document the rule in SPEC 7.5 (and wherever the eight-light cap is stated), and fix the WP-0018 bullet's "whatever their order in the snapshot" to match.
- Goldens: the demo and the render tests likely have no frame with more than eight lights; add a render test that has.

## Deliverables
- Nearest-first light choice with a hold margin; render tests; SPEC 7.5.

## Steps
- [ ] Rank lights by reach distance with a hold margin; shadows assigned among the chosen.
- [ ] Render tests; goldens; SPEC.

## Acceptance criteria
1. A render test with twelve lights lights the eight nearest by reach distance (checked on the chosen set and on a golden), whatever their order in the snapshot, and a shadowed light beside the eye placed last in the snapshot still gets its shadow.
2. A test moving the camera slowly along a row of lights shows each light enters or leaves the chosen set at most once per crossing of the margin (no frame-to-frame flicker).
3. Existing goldens are unchanged (no scene in them has more than eight lights); `make crawl-tour` meets SPEC 8.6 and its numbers are in the Handoff.
4. `make lint` and `make test` pass.

## Verify
```
cargo test -p oxel-render
cargo test -p oxel-demo
```

## Out of scope
- Raising `MAX_LIGHTS`, clustered or tiled lighting, per-light priorities set by the game.

## Progress log

## Review

## Try it

## Handoff
