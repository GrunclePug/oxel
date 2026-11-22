---
id: WP-0145
title: Sun-shadow caster knockouts, and find what casts the straight shadow on a submerged bed
milestone: M5
lane: water
status: todo
depends_on: [WP-0144]
builder: code-hard
reviewer: review
owns: [crates/oxel-core/**, crates/oxel-terrain/**, crates/oxel-render/**, crates/oxel-app/**, crates/oxel-tool/**, games/demo/**, SPEC.md, docs/**, README.md]
delegate: none
mode: single
skills: []
---

## Goal
A game can find out which kind of geometry casts a given sun shadow, in its own scene. Use that to find and remove the straight-edged sun shadow that still lies across a river bed below sea level (Edge A). This runs before W6, whose god rays and caustics read the sun shadow under water.

## Context
- **Read first:**
  - WP-0142 and WP-0143 (their Handoffs and Reviews, and the `shadow-cascades` overlay);
  - WP-0140's `--water-debug` modes;
  - SPEC 7.5, which covers the sun cascades and the caster passes;
  - SPEC 7.11.
- **What a game measures on 0.149.0** (RTX 4080, 2x, mean step on a 0 to 765 scale):
  - **Steps by mode:**

    | Mode | Edge A step |
    |---|---|
    | `off` | 9.6 |
    | `no-shadows` | 1.5 |
    | `no-bed-colour` | 0.6 |
    | `no-transmission` | 1.3 |

  - **`shadow-cascades`:** there is no cascade change and no texel discontinuity along the edge. Both sides are in the same cascade, and the cascade blend crosses the frame elsewhere. So it isn't a cascade or bias seam.
  - **What's left:** something casts a straight-edged sun shadow onto the bed. Left of the line the bed is shadowed, and right of it the bed is lit. The line runs from the near shore to the far bank, roughly away from the camera, with the sun from behind-left.
- **The game's suspects, in order:**
  1. **Water geometry in the sun caster pass.** That covers the river ribbon, the extended draw domain, a skirt or a section end. Water shouldn't cast an opaque sun shadow onto its own bed; at most it attenuates light or casts caustics.
  2. **A terrain chunk edge, skirt or LOD seam** in the caster pass.
  3. **The fine map's lateral coverage bound** defaulting to shadowed outside it.
- **The demo hasn't reproduced this scene's shadow.** WP-0143's fixture shows a cascade-bias cause, which is now fixed. So the main deliverable is the tool that lets the game identify the caster, plus a fix for whatever audit of the caster passes finds.
- **Policy.**
  - Lavapipe is for correctness: goldens, dumps and replays.
  - Look and cost are judged on the RTX 4080 (SPEC 2, provisional budget).
  - The demo is authored independently.

## Deliverables
1. **New `--water-debug` modes**, render-only and off by default, documented with the others:
   - **A caster-category view** that tints each sun-shadowed receiver pixel by what occluded it: terrain, terrain skirt or LOD seam, water geometry, models, foliage or other. Record a category id in the shadow map, or render one map per category for the debug mode only.
   - **Caster knockouts**, one per category, each removing that category from every sun cascade's caster pass: `no-sun-casters-terrain`, `no-sun-casters-water`, `no-sun-casters-models` and `no-sun-casters-foliage`.
   - **A coverage overlay** that marks receivers outside the fine map's lateral bounds, and shows what the shader falls back to there.
2. **An audit of the sun caster passes:**
   - Does any water geometry (ribbon, extended domain, ocean, skirts) draw into them?
   - Do terrain skirts or chunk edges cast straight shadows?
   - What happens outside the lateral bounds?

   Fix anything wrong: water mustn't cast an opaque sun shadow on its own bed, and coverage mustn't default to shadowed. Add tests that fail on 0.149.0.
3. **Demo fixtures:** add one that exercises each new mode at 1x and 2x on a submerged river bed. If the audit finds a cause, add a fixture that reproduces it.

## Steps
- [ ] Add the caster-category view, the knockouts and the coverage overlay, with tests that each mode changes only what it names.
- [ ] Audit the caster passes, and fix what's wrong, with failing-before tests.
- [ ] Look at the frames on both adapters, then run format, lint and workspace tests.

## Acceptance criteria
1. Every new mode works in all runners at 1x and 2x. They're off by default, change no dumps, and are documented (tests).
2. The audit's findings are in the Handoff. Each defect it finds is fixed, with a test that fails on 0.149.0.
3. Default rendering is unchanged unless a named fix changes it. Changed goldens are named and explained.
4. `make lint`, `make test` and `make build` pass.

## Verify
```
make lint
make test
make build
```

## Out of scope
- W6.
- W3.

## Progress log

## Review

## Try it

## Handoff
