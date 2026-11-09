---
id: WP-0011
title: Preview skinned bodies and animation frame strips
milestone: M2
lane: tools
status: done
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
- [x] Read bodies in the preview tool and build with them.
- [x] Body sheets; animation strips.
- [x] Goldens; README.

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
- 2026-11-08 17:12 [runner] round 1 started for builder code-hard
- 2026-11-08 17:21 [builder claude-opus-medium] Preview reads bodies and builds with build_with; body sheets and animation strips done; goldens for the woman and a test animation; README updated. Next: verify.
- 2026-11-08 17:21 [builder claude-opus-medium] Body turntable plus LOD tiles; anim frame strip front and side with tick labels; hand-written skeleton fails clearly
- 2026-11-08 17:21 [builder claude-opus-medium] Goldens preview-body-woman and preview-anim-wave blessed, existing goldens unchanged; README preview usage updated; make lint passes
- 2026-11-08 17:23 [runner] builder session ran on claude-opus-medium
- 2026-11-08 17:23 [runner] verification skipped: the builder's wpo verify passed on this tree (only the WP file changed since)
- 2026-11-08 17:25 [runner] reviewer session ran on claude-opus-high
- 2026-11-08 17:25 [runner] verified and review passed; done

## Review
### Review 1, round 1 (claude-opus-high for review, 2026-11-08 17:25)
I found no blocking problems in WP-0011, and every acceptance criterion is met. I made no edits.

**What I checked by running it**
- **Try it, first command:** `make preview ASSET=body/woman` succeeds and writes `target/preview/body-woman.png`.
- **Try it, second command:** `make preview ASSET=anim/walk` fails as the WP says, with "oxel: anim/walk animates skeleton/figure, a hand-written skeleton that no body is rigged to, so there is no mesh to show it on; …".
- **Lint:** `make lint` passes.
- **Goldens:** `git status` shows only the two new goldens as untracked. No existing golden changed.

**Criteria**
1. **Body sheet:** `preview-body-woman.png` is the right sheet. She faces the camera at yaw 0, turns through 8 yaws at elevations 10 and 35, and the LOD row reads "LOD 0", "LOD 1 <90PX", "LOD 2 <40PX" and "LOD 3 <1PX" marked CULLED. Those thresholds match `games/demo/assets/body/woman.ron`, and `body/woman` is in `previews_match_goldens`.
2. **Animation strip:**
   - `preview-anim-wave.png` shows 8 frames labelled T 0 to T 21, in a front row and a side row, across the 24-tick cycle.
   - The hand-written-skeleton error names its reason and is covered in the edge cases.
   - The posing tick is exact. The renderer is called with `render(&s, &s, 1.0)`, so it poses at the snapshot's own tick. The camera is about 2.3 m from the body centre, inside the 8 m band that is posed every frame (`renderer.rs:1612`). Each tile uses a new key, so no cached pose is reused.
3. **Unchanged goldens and lint:** both confirmed above.

**Handoff claims**
- "computed the way `pack_bodies` computes it": `body_frame` (preview.rs:726) matches `renderer.rs:1726-1738`.
- `read_assets` already existed (`build.rs:78`), and `build.rs` is unchanged.
- The missing-body error is raised before `Gpu::new` (preview.rs:158-166).
- `skeleton/<body>` naming matches `body.rs:29`.
- The `README.md` edits only cover the new `body` and `anim` kinds.

**Determinism:** none of the new code is simulation code. It uses `libm::sin`/`tan`, and glam is built with `libm`. There is no `HashMap` and no clock, and every tile key is fixed.

FINDING R1-F1 NON-BLOCKING crates/oxel-tool/src/preview.rs:726
  Basis: The point of the strip is to judge an animation by eye (WP Goal). The golden shows the raised hand reaching the top edge of the tile at T 9 to T 15, most clearly in the side row.
  Problem: `anim_sheet` frames the animation with the rest pose's bounding sphere. Any limb that reaches past it, such as an arm overhead or a kick, is cut off in exactly the frames worth looking at.
  Fix: frame the strip on the bounds of the sampled poses, or add headroom (for example a larger `fit`) for animation strips.

FINDING R1-F2 NON-BLOCKING README.md:89
  Basis: The README's `oxel preview --assets games/demo/assets anim/<name>` example has no demo animation it works on. The only one, `anim/walk`, fails because it animates the hand-written `figure` skeleton.
  Problem: Anyone who follows the README with the demo's assets will hit the error. The preceding sentence does say "for animations of a body's rig", so the README isn't wrong, but the example can't be run as is.
  Fix: once WP-0010 adds animations on the woman's rig, replace `<name>` with one of them.

FINDING R1-F3 NON-BLOCKING crates/oxel-tool/tests/preview.rs:90
  Basis: test gap.
  Problem: Only a looping animation is rendered by a test. The held end pose of a non-looping animation, the extra column, is checked only through `strip_ticks`'s list of ticks, not through an actual render.
  Fix: optionally add an edge case that renders a non-looping animation and checks the sheet's width, which counts the end-pose column.

VERDICT: PASS

## Try it
```
make preview ASSET=body/woman
# open target/preview/body-woman.png: the woman facing the camera in the first tile,
# turning through eight yaws at elevations 10 and 35, then LOD 0, LOD 1 <90PX,
# LOD 2 <40PX (smaller and coarser) and LOD 3 <1PX marked CULLED.
make preview ASSET=anim/walk
# fails: anim/walk animates skeleton/figure, a hand-written skeleton that no body is
# rigged to, so there is no mesh to show it on.
```
An animation on the woman's rig (`skeleton: "woman"`) previews as a strip, from the front and the side, labelled `T 0`, `T 3`, and so on. The golden `crates/oxel-tool/tests/golden/preview-anim-wave.png` shows the test animation `WAVE` from `crates/oxel-tool/tests/preview.rs`.

## Handoff
- `oxel preview` reads every asset, glTF bodies included (`build::read_assets` and `AssetSet::build_with`), for every kind. `crates/oxel-asset/src/build.rs` is unchanged: `read_assets` already existed.
- `body/<name>`: the sheet uses one single-level copy of the body per level (`<name>#lod<i>`) so each tile shows exactly its level, as model sheets do. A tracks-free clip `preview_rest#<name>` holds the rest pose. Bodies are turned 180 degrees so that yaw 0 shows the front. Framing uses the full-detail bounding sphere, computed the way `pack_bodies` computes it. LOD tiles sit at the distance where each level first applies, clamped to the turntable distance, as for models.
- `anim/<name>`: shown on the first body whose rig is the animation's skeleton, at full detail, about 2.3 m away (inside the 8 m band, so each tile is posed at its exact tick; the tool fails if a body is ever too large for that). Ticks are one every `ceil(length / 8)` across one cycle; a non-looping animation adds its end pose (`strip_ticks`, unit tested). An animation on a skeleton that no body is rigged to fails with a message naming the reason, before the GPU is opened.
- Criterion 3: before the new goldens existed, `cargo test -p oxel-tool` with the new code matched all 11 existing preview goldens; only the two new ones failed as missing. `make golden` then wrote only `preview-body-woman.png` and `preview-anim-wave.png`; `git status` showed no other golden changed. The edge cases still pass, and `make lint` passes.
- The edge-case assets now copy `skeleton/`, `anim/` and `body/` as well. They add `anim/wave.ron`, and three more failure cases: `anim/walk` (hand-written skeleton), `anim/nope` and `body/nope`.
