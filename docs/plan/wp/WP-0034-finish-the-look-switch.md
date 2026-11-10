---
id: WP-0034
title: Finish the look switch: shadow cost, carried-light glare and dead palette fields
milestone: M3
lane: look
status: todo
depends_on: [WP-0021]
builder: code-hard
reviewer: review
owns: [crates/oxel-render/**, crates/oxel-asset/**, crates/oxel-core/src/snapshot.rs, crates/oxel-core/src/lib.rs, crates/oxel-app/**, games/demo/**, SPEC.md, docs/look.md, docs/look/**, docs/performance.md, docs/stability.md]
delegate: none
mode: single
skills: []
---

## Goal
The rich look runs within the headless budget on lavapipe again, the first-person arm and lantern are lit like the rest of the scene instead of glaring white, and no palette-era field is left in the engine's types.

## Context
- WP-0021 (read its whole Handoff, "AC5, frame time" and "Open") left three things:
  1. **Lavapipe frame time** on the demo tour: mean 74.1 ms, p95 92 ms, against SPEC 2's 40 ms headless budget. Shadows cost 53.8 ms: the moving 12,000-triangle body is in reach of the shadowed lights, so every face of every such light redraws each tick; world 17 ms (PBR plus 16-tap PCSS per shadowed light). Every test run and CI pays this. Levers named: a lower body LOD for shadow casters, smaller faces for distant lights, fewer PCSS taps. Also consider: redraw only the cube faces whose frustum the moving caster touches (most of the six don't), and a static-caster cache with the dynamic caster drawn on top (two layers or a copy). Pick by measurement; quality on the RTX 4080 must not drop visibly (compare shots).
  2. **First-person glare:** the arm and lantern are near white because the lantern light sits about 15 cm from the hand at exposure 6, with inverse-square falloff softened only by +0.04 m². Fix it in shading, not by moving the light (the light position is in the dump): e.g. treat a light as a sphere of a given radius (a representative-point area light, which also softens close falloff physically), with the carried lantern's emitter radius in its data; or exclude the viewmodel's own carried light from the viewmodel's direct light and give it a fill. Say which and why; first-person goldens must show a lit, not blown-out, hand and lantern.
  3. **Dead fields:** `oxel-core`'s `Environment.palette`, `bands`, `band_dither` and `Fog.steps` and `oxel-asset`'s `SceneData`/`FogData` shims for them: delete them together (the scene format already rejects the fields).
- barrow (`../barrow`) is being moved to the look path in its own WP at the same time; keep any API change here small and list it in the Handoff.

## Deliverables
- Shadow-pass and world-pass cost cuts with before/after numbers; light radius (or equivalent) for close lights; dead fields removed; goldens; SPEC 2, 5.7, 7.5, 7.6 updated.

## Steps
- [ ] Measure where the shadow time goes per light and face; cut it; re-measure.
- [ ] Close-light shading fix; first-person goldens.
- [ ] Remove the dead fields; SPEC.

## Acceptance criteria
1. Demo tour on lavapipe (the dev machine): mean frame time at or under 40 ms, numbers per pass before and after in the Handoff and `docs/performance.md`; RTX 4080 numbers too.
2. Third-person and gallery goldens shot side by side before/after show no visible loss of shadow quality (described in the Handoff).
3. First-person goldens (vm-*, tour first-person shots) show the hand and lantern lit with visible shading, not clipped white (describe, and report the brightest pixel value of the hand region before and after).
4. No `palette`, `bands`, `band_dither` or fog `steps` field remains in `crates/` (grep).
5. Dumps unchanged; `make lint` and `make test` pass.

## Verify
```
cargo test -p oxel-render
cargo test -p oxel-demo
```

## Out of scope
- Rotation crawl (WP-0022), parallax, sky.

## Progress log

## Review

## Try it

## Handoff
