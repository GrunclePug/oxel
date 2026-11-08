---
id: WP-0008
title: Sample distant animation less often
milestone: M2
lane: m2
status: todo
depends_on: [WP-0007]
builder: code-hard
reviewer: review
owns: [crates/oxel-render/**]
delegate: none
mode: single
skills: []
---

## Goal
Skinned characters far from the camera are posed less often (SPEC 7.9, M2 step 5): each is sampled in a distance band at 60, 20, 10 or 5 Hz, snapped to whole steps so it is deterministic, and a character whose sample tick has not changed reuses its joint palette, so crowds cost less CPU.

## Context
- SPEC 7.9: "The renderer samples animation in distance bands at 60, 20, 10 and 5 Hz. The sample tick is `floor(tick / step) * step`, so stepped animation is deterministic and identical between runs. Close objects get more frames, and far objects step like sprites." SPEC 5.15: sampling happens in the renderer after culling.
- The SPEC leaves the band distances open. Use, from the camera to the instance: under 8 m, 60 Hz (step 1, sampled at the fractional render tick as WP-0007 does now); 8 to 20 m, 20 Hz (step 3); 20 to 40 m, 10 Hz (step 6); beyond 40 m, 5 Hz (step 12). At 8 m a body is about 35 canvas pixels tall (WP-0003/4). Bands switch with 15% hysteresis, as mesh levels do (`select_lod` in `crates/oxel-render/src/renderer.rs`), kept per instance key.
- Stepped bands sample at whole ticks (`floor(tick / step) * step`), so they do not interpolate between snapshots: far characters step like sprites, by design.
- WP-0007 samples every skinned instance every frame (`renderer.rs`, the skinned branch near `select_lod`); this WP adds the band, the snapped tick and a per-instance cache of the last (sample tick, `Skinned`) with its palette.

## Deliverables
- Band selection by camera distance with hysteresis; the snapped sample tick; palette reuse while the sample tick and `Skinned` are unchanged.
- Tests: band choice at and around each threshold, both directions; a scene of four bodies, one per band, rendered over consecutive ticks, where each body's palette changes only on its band's steps; a palette reused on unchanged ticks (counted).

## Steps
- [ ] Choose a band per skinned instance from its distance, with hysteresis.
- [ ] Snap the sample tick; reuse palettes while it is unchanged.
- [ ] Tests; check WP-0007's goldens.

## Acceptance criteria
1. Bands follow the distances above, with 15% hysteresis per instance key; a unit test pins the choice at each threshold coming closer and going away.
2. Over 24 consecutive ticks, a body in each band gets a new palette on exactly the ticks its step allows (every tick, every 3rd, 6th and 12th) and reuses it otherwise; a counter or test hook shows the reuse.
3. Bodies under 8 m still sample at the fractional render tick, so WP-0007's goldens (all within 8 m) are unchanged; every existing golden is unchanged.
4. Two runs give identical images; the snapped tick uses integer arithmetic.

## Verify
```
cargo test -p oxel-render
```

## Out of scope
- Mesh level selection (unchanged); the demo's player and animations (step 6); first person (step 7).

## Progress log

## Review

## Try it

## Handoff
