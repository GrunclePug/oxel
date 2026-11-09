---
id: WP-0010
title: Make the demo's player an animated woman
milestone: M2
lane: m2
status: todo
depends_on: [WP-0009, WP-0011]
builder: code-hard
reviewer: review
owns: [games/demo/**, docs/demo.png, README.md]
delegate: none
mode: single
skills: []
---

## Goal
The demo's player is the woman body, animated in third person with idle, walk, run and sprint clips that follow the walker's gait with crossfades, and still pixel-stable (M2 step 6), so the engine's skinned characters are shown and tested end to end.

## Context
- SPEC M2 step 6: "The demo's player as a female body, idle, walk and run animations ... Third-person walkthrough goldens; crawl targets (8.6) still hold with an animated character on screen; preview sheets reviewed." Characters are female by default.
- The body: `games/demo/assets/body/woman.ron` / `.glb`, skeleton `skeleton/woman`, 53 bones: `Root, pelvis, spine_01..03, neck_01, head, clavicle_*, upperarm_*, lowerarm_*, hand_*` (fingers), `thigh_*, calf_*, foot_*, ball_*` with `_l`/`_r`.
- Animations are text keyframes (SPEC 9.6): offsets from rest about the body's axes (X right, Y up, Z back), slerped; a seamless loop repeats its first key at `length`. Write `idle`, `walk`, `run` and `sprint` as `games/demo/assets/anim/*.ron` on `skeleton/woman`: idle a slight breathing sway; walk, run and sprint as cycles whose stride matches their speeds (1.6, 3.5, 6.0 m/s), so feet do not slide visibly. Check them with `oxel preview anim/<name>` (WP-0011) and look at the strips.
- The old `games/demo/assets/anim/walk.ron` and `skeleton/figure.ron` belong to the box figure; the figure model and its skeleton and animation go once the player is the body (the box figure is no longer wanted).
- The walker reports its gait (WP-0009); the demo picks the clip from it and crossfades on a change (`AnimState`, about 8 ticks). In third person the body is drawn skinned; in first person it is `SHADOW_ONLY`, as SPEC 5.13 says (arms in first person are step 7).
- Goldens: the tour's walkthrough dump and screenshots change (the player is now the body), and a new third-person segment with Shift (sprint) and Ctrl (walk) belongs in the tour script. Rewrite them and look at every shot. `docs/demo.png` is tour frame 539 scaled 3x; regenerate it the same way.
- Preview strips (WP-0011) frame the body by its rest pose, so a limb raised past it is cut off at the tile's top; judge such frames knowing that. The README's `oxel preview ... anim/<name>` example has no demo animation on a body yet: point it at one of the new animations.
- The crawl gate: `make crawl-tour` measures pixel stability along the tour (SPEC 8.6 targets, `docs/stability.md`); the targets must still hold with the animated woman in frame.

## Deliverables
- The player drawn as the woman with gait-driven, crossfaded animations; the four animation files; the box figure, its skeleton and its walk animation removed.
- The tour script extended with walk and sprint; updated goldens and `docs/demo.png`; the crawl report's numbers in the Handoff.

## Steps
- [ ] Write the four animations; check each strip with `oxel preview`.
- [ ] Draw the player as the body; choose and crossfade clips by gait.
- [ ] Remove the box figure; extend the tour; rewrite goldens; regenerate `docs/demo.png`.
- [ ] Run `make crawl-tour`; record the numbers.

## Acceptance criteria
1. In third person the player is the woman, playing idle when still, walk with Ctrl, run by default and sprint with Shift, crossfading on each change; the tour's goldens show each.
2. Each animation loops seamlessly (first key repeated at `length`) and its stride matches its speed within 15% (measured from the foot bones over one cycle in a test).
3. `make crawl-tour` meets the SPEC 8.6 targets; the numbers are in the Handoff.
4. The box figure model, skeleton and animation are gone, nothing refers to them, and the demo builds; `make lint` and `make test` pass.

## Verify
```
cargo test -p oxel-demo
make crawl-tour
```

## Out of scope
- First-person arms and the viewmodel pass (step 7); a stamina bar; clothes and hair.

## Progress log

## Review

## Try it

## Handoff
