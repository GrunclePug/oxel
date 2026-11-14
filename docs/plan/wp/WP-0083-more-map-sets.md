---
id: WP-0083
title: Let a game use more than 64 material map sets
milestone: M4
lane: assets
status: todo
depends_on: [WP-0024]
builder: code
reviewer: review
owns: [crates/oxel-asset/src/**, crates/oxel-asset/tests/**, crates/oxel-render/src/**, crates/oxel-render/tests/**, SPEC.md, docs/**, games/demo/**]
delegate: none
mode: single
skills: []
---

## Goal
A game with dozens of dressed characters, garments and buildings can load every material it authors. The map-set limit is high enough for a full town, and two materials whose maps are byte-identical share one layer instead of using two.

## Context
- `crates/oxel-asset/src/library.rs:80` sets `MAX_MAP_SETS = 64`, and asset validation rejects the 65th textured material with "a game may have at most 64 map sets" (around line 1160). The renderer builds one texture array with `depth_or_array_layers: layers` (`crates/oxel-render/src/look.rs:599`).
- A game hit the limit on 2026-11-13. It had 55 map sets before adding townsfolk. To fit five residents it made every resident share the player's skin, eye, brow, lash and shoe maps, deleting byte-identical copies by hand, and reached exactly 64. Its next feature (carried gear and clothing) then took it to about 70, and the build fails. Its residents have also lost their own skin tones, which the game wants back once the limit allows. Expect a town of a few dozen people plus gear, buildings and terrain to need well over 100 map sets.
- **The fix, two parts:**
  1. **Share identical maps.** When two materials' map files are byte-identical (all maps in the set), give them the same layer. Then a game doesn't have to delete copies by hand to fit, and the shared layer counts once.
  2. **Raise the limit.** wgpu's default `max_texture_array_layers` is 256, and lavapipe and the target GPUs allow at least that. Take the limit from what the device and memory budget allow, and say in the Handoff how much GPU memory 256 full map sets would cost at the current map resolutions. If 256 is too much memory for one array, split the sets across several arrays or reduce resolution for far detail; choose and say why. The error for going over the new limit stays as clear as today's, with its file and line.
- **Runs beside WP-0080** (look lane), which also changes `crates/oxel-asset/src/library.rs` (`build_base`) and `crates/oxel-render/src/renderer.rs` (shadow face signatures). Keep to the map-set code so the two merge cleanly.
- Keep deterministic layer order (the order materials are validated), so goldens don't change for a game under the old limit.

## Deliverables
- Shared layers for identical map sets and a higher (or device-derived) limit in `oxel-asset` and `oxel-render`, tests, and SPEC text for the new limit and the sharing rule. The demo keeps working unchanged.

## Steps
- [ ] Deduplicate identical map sets onto one layer.
- [ ] Raise the limit; size the renderer's map arrays to match.
- [ ] Tests; SPEC; memory cost in the Handoff.

## Acceptance criteria
1. Unit test: two materials with byte-identical maps get the same layer, and a material with one differing map gets its own.
2. Unit test: a library with 200 distinct map sets validates, and one over the new limit fails with the file and line of the first material over it.
3. A render test draws a scene using a layer above 64 on the software adapter, and the material's texture appears (not a fallback colour).
4. The demo's goldens are unchanged.
5. `make lint` and `make test` pass.

## Verify
```
cargo test -p oxel-asset
cargo test -p oxel-render
make lint
make test
make build
```

## Out of scope
- Texture streaming, virtual texturing, any game's content.

## Progress log

## Review

## Try it

## Handoff
