---
id: WP-0011
title: Preview skinned bodies and animation frame strips
milestone: M2
lane: tools
status: todo
depends_on: [WP-0008]
builder: code-hard
reviewer: review
owns: [crates/oxel-tool/**, crates/oxel-asset/src/build.rs, README.md]
delegate: none
mode: single
skills: []
---

## Goal
`oxel preview` shows skinned bodies and animations (SPEC 10, M2 step 6): a body as a turntable at each detail level, and an animation as a frame strip on its body, so animations can be judged by eye before they reach a game.

## Context
- SPEC 10 "Preview (`oxel preview`)": contact sheets through the real renderer; "Animations (M2): a frame strip at the asset's rate." `crates/oxel-tool/src/preview.rs` handles model, texture and material today and rejects other kinds.
- WP-0005's handoff: `build::read_sources` leaves out `body/`, so the preview tool builds a game's assets without bodies; to preview bodies it must read the `.glb` binaries too and build with `AssetSet::build_with` (`crates/oxel-asset/src/build.rs`, `library.rs`).
- Skinned rendering (WP-0007) takes `Instance.skinned: Some(Skinned { body, anim })`; posing is `oxel-anim` through the renderer; animation LOD (WP-0008) samples bodies under 8 m every frame, which a preview should stay within.
- An animation names a skeleton; for a body's skeleton (`skeleton/<body>`), preview it on that body. An animation on a hand-written skeleton has no mesh to show: say so clearly rather than failing obscurely.
- The demo's body is `games/demo/assets/body/woman.glb` (53 bones, MPFB game-engine rig).

## Deliverables
- `oxel preview body/<name>`: a turntable (eight yaws, two elevations like models) at rest, plus one tile per detail level.
- `oxel preview anim/<name>`: a frame strip of the animation on its body, a frame every few ticks across one cycle (front and side rows), labelled with the tick.
- Preview goldens for the woman and for one small test animation, and the README's preview usage updated.

## Steps
- [ ] Read bodies in the preview tool and build with them.
- [ ] Body sheets; animation strips.
- [ ] Goldens; README.

## Acceptance criteria
1. `oxel preview --assets games/demo/assets body/woman` writes a sheet showing her turntable at rest and her three levels; a preview golden covers it.
2. `oxel preview anim/<name>` for an animation on a body's skeleton writes a frame strip across one cycle with tick labels; a golden covers a small test animation; an animation on a hand-written skeleton fails with a message that names the reason.
3. Existing preview goldens and commands are unchanged; `make lint` passes.

## Verify
```
cargo test -p oxel-tool
```

## Out of scope
- The demo's animations and player (WP-0010); editing or authoring tools.

## Progress log

## Review

## Try it

## Handoff
