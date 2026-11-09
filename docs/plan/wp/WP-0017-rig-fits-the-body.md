---
id: WP-0017
title: Fit body rigs to their mesh and check it at build
milestone: M2
lane: m2
status: done
depends_on: [WP-0016]
builder: code
reviewer: review
owns: [crates/oxel-asset/src/body.rs, games/demo/bodies/**, games/demo/assets/body/**, games/demo/assets/anim/**, games/demo/src/carry.rs, games/demo/tests/**, docs/demo.png, SPEC.md, crates/oxel-render/src/renderer.rs, crates/oxel-render/tests/**, crates/oxel-anim/src/tests.rs, crates/oxel-tool/src/anims.rs, crates/oxel-tool/tests/preview.rs, crates/oxel-tool/tests/golden/**]
delegate: none
mode: single
skills: []
---

## Goal
A skinned body's skeleton is fitted to its own mesh, and the asset build rejects a body whose bones stray outside it, so no game ships a rig sized for MPFB's default body.

## Context
- Found in barrow (a 1.55 m body): MPFB2's `HumanService.create_human(..., detailed_helpers=False)` drops the `joint-*` vertex groups the rig is fitted from, so every bone falls back to the rig file's default-body position. Her skeleton was about 1.3x too tall for her mesh. Passing `detailed_helpers=True` (and still deleting the helper geometry and groups afterwards, as the script already does for the mask helpers) fixes it. The demo's `games/demo/bodies/woman.py:62` still passes `False`; her body is near MPFB's default, so the error is smaller, but her bones are not hers.
- Fix the demo: `detailed_helpers=True`, `make bodies`, `make anims`, then re-measure the carry tables (`games/demo/src/carry.rs`, regenerator `cargo test -p oxel-demo --test carry print_carry_tables -- --ignored --nocapture`) and the viewmodel offsets in `carry()` if the hand moved. Goldens and `docs/demo.png` (tour frame 539, 3x) will change: rewrite them and look at each.
- The build check (`crates/oxel-asset/src/body.rs`, where `HEIGHT_RANGE` is checked): every bone's rest position composed to body space must lie inside the mesh's bounding box grown by a small margin (pick it, e.g. 5 cm, and say why); otherwise a clear error naming the worst bone, its position and the box. Test it with a body whose skeleton is scaled 1.3x (fails) and the demo's woman (passes). Document the rule in SPEC 9.6 next to the height range.
- Also in the demo's `games/demo/tests/carry.rs`: the crossfade check runs only over neighbouring gaits (`GAITS.windows(2)`), but play goes straight from idle to run (Forward from a standstill) and between any two gaits. Check every ordered pair of different gaits.
- **Re-evaluation note (2026-11-08).** The round-1 block was real. The engine's render tests load the demo's `woman.glb` (`crates/oxel-render/src/renderer.rs` test `hold_pose_grips_the_carried_lamp`, `crates/oxel-render/tests/{viewmodel,bodies,attach}.rs`) and copy the demo's carry offsets, so the fitted rig breaks them. Owns now covers `crates/oxel-render/src/renderer.rs` (its test module only: change no renderer code), `crates/oxel-render/tests/**` (the mirrored constants and the render goldens), and `crates/oxel-anim/src/tests.rs` (it loads the woman too; touch it only if its tests fail). WP-0018 also owns `crates/oxel-render/**`, but it depends on this WP and hasn't started, so they don't clash. Next round: keep round 1's work (rig check, rebuilt body, anims, carry tables, gait pairs, demo goldens, SPEC 9.6). Update the mirrored offsets to match `games/demo/src/carry.rs` exactly: the renderer test's `eye`/`arms`/`body`, and `arms`/`in_hand`/`in_hand_rot` in `viewmodel.rs`. Keep the test tolerances as they are. Then rewrite the render goldens that changed (round 1 found body-raise-20, body-crossfade, body-near, body-shadow, vm-turn-0, vm-close-wall, vm-wall and vm-rest), look at each one, and list them in the Handoff. For `docs/demo.png`, use approval WP-0017-A1 (`wpo run-approved`) once it's answered, or else make it with the repo's own make target. Finish with `make lint` and `make test`, and give the old woman's result (passed, worst bone ring_03_r 3.5 cm outside the box) in the Handoff.
- **Re-evaluation note (2026-11-08), after round 2.** The round-2 block was real too. The re-evaluator ran the whole workspace with `--no-fail-fast` on round 2's tree. Every crate passes except `oxel-tool`, which has exactly two failures, both of them stale pins on the woman's old unfitted rig:
  - `crates/oxel-tool/src/anims.rs` test `rest_positions_come_from_the_body` (line 815) pins hip, knee, ankle, ball, upper and lower to the old rig.
  - `crates/oxel-tool/tests/preview.rs` test `animation_strip_matches_golden` (line 103) compares against the golden `crates/oxel-tool/tests/golden/preview-anim-wave.png`.
  - No active WP owns `oxel-tool`, so owns now adds `crates/oxel-tool/src/anims.rs` (its test module only: change no tool code), `crates/oxel-tool/tests/preview.rs` and `crates/oxel-tool/tests/golden/**`.
  - Keep all of round 1's and round 2's work.
  - In `rest_positions_come_from_the_body`, re-measure the six pinned values from the fitted woman. Use 3 decimals, as now, and keep `tol = 0.0006` and the scaled-body half unchanged. Rewrite the line-813 comment so it no longer credits `gen_anims.py` (e.g. "measured from the fitted woman").
  - Re-bless `preview-anim-wave.png` only, look at it, and confirm with `git status` that no other preview golden changed.
  - **`docs/demo.png`:** there is no make target for it. Earlier WPs rendered it with `cargo run -p oxel-demo -- headless --script tour --ticks 540 --shots 539 --display 960x540` (it writes `display-000539.png`), looked at it, and copied it over `docs/demo.png`. Render it and look at it. If approval WP-0017-A1 has been answered, run it with `wpo run-approved WP-0017-A1`. If A1 is still unanswered after every other step is done, `docs/demo.png` is the only thing left: set blocked for that alone and say so.
  - Then run `make lint` and `make test`, both of which must pass, and list every changed golden in the Handoff.

## Deliverables
- The demo's body rebuilt with a fitted rig; its anims, carry tables, goldens and `docs/demo.png` updated.
- The rig-fits-mesh check with tests; SPEC 9.6.
- The carry test over every ordered gait pair.

## Steps
- [x] Add the rig check and its tests; see whether today's demo body passes.
- [x] Rebuild the demo's body fitted; anims; carry tables; goldens; `docs/demo.png`.
- [x] Every gait pair in the carry test; SPEC.

## Acceptance criteria
1. A body whose bones lie outside its mesh's box (beyond the margin) fails the asset build with the bone named; the rebuilt woman passes. Say in the Handoff whether the old woman passed or failed and by how much.
2. `make bodies` and `make anims` regenerate the demo's body and cycles byte for byte when run twice; strides stay within 15% (the `anims` test).
3. The carry test checks every ordered pair of different gaits and passes at 6 cm.
4. Changed goldens and `docs/demo.png` are looked at; `make lint` and `make test` pass.

## Verify
```
cargo test -p oxel-asset
cargo test -p oxel-demo
```

## Out of scope
- Clothes, hair, textures; new gaits; barrow (it already has the fix).

## Progress log
- 2026-11-08 22:41 [runner] round 1 started for builder code
- 2026-11-08 22:55 [builder claude-opus-low] Rig check (RIG_MARGIN 5 cm) with tests done; old woman passed, worst bone ring_03_r 3.5 cm outside the box; rebuilt woman with detailed_helpers=True has every bone inside (0 m); make bodies and make anims byte-identical over two runs; carry tables, body, arms, in_hand_rot re-measured; every ordered gait pair checked, overall 1.01 cm; demo goldens re-blessed and viewed; SPEC 9.6; make lint passes. Waiting on approval WP-0017-A1 to copy docs/demo.png.
- 2026-11-08 22:55 [builder claude-opus-low] BLOCKED: make test needs edits outside owns. The fitted rig moves her rest hand 8 cm, so crates/oxel-render/src/renderer.rs:2622-2624 (hold_pose_grips_the_carried_lamp mirrors carry eye/arms/body) must become arms (0.0483,-1.4791,-0.0804) body (0.1307,1.2891,-0.4266), crates/oxel-render/tests/viewmodel.rs:116 arms likewise (check in_hand/in_hand_rot there too), and render goldens body-raise-20, body-crossfade, body-near, body-shadow, vm-turn-0, vm-close-wall, vm-wall, vm-rest need re-blessing. Please add crates/oxel-render/src/renderer.rs, crates/oxel-render/tests/viewmodel.rs and crates/oxel-render/tests/golden/** to owns.
- 2026-11-08 22:55 [runner] builder session ran on claude-opus-low
- 2026-11-08 22:55 [runner] builder reported blocked; a re-evaluation decides whether the block is real
- 2026-11-08 22:55 [runner] re-evaluating: its builder reported itself blocked
- 2026-11-08 22:56 [runner] evaluator session ran on claude-opus-high
- 2026-11-08 22:56 [runner] re-evaluation decided revise
- 2026-11-08 22:56 [runner] round 2 started for builder code
- 2026-11-08 22:56 [runner] fresh builder session: the re-evaluation decided 'revise'
- 2026-11-08 22:57 [runner] builder session ran on claude-opus-low
- 2026-11-08 22:57 [runner] the previous builder session on claude-opus-low wrote its handoff (3,106 characters)
- 2026-11-08 23:00 [builder claude-opus-low] Round 2: renderer.rs hold_pose test arms/body and viewmodel.rs arms/in_hand/in_hand_rot now match games/demo/src/carry.rs exactly; make golden re-blessed render goldens (body-crossfade, body-mid, body-near, body-raise-20, body-raise-40, body-shadow, vm-close-wall, vm-rest, vm-turn-0, vm-turn-1, vm-walk, vm-wall); viewed vm-rest, vm-wall, body-near: hand grips the lantern. oxel-render and oxel-anim tests pass. BLOCKED: make test fails in crates/oxel-tool/src/anims.rs test rest_positions_come_from_the_body (line 815), outside owns. It pins the old unfitted rig rest positions (hip [0.925,0.102] etc); the fitted woman gives hip [0.8704,0.0888]. Please add crates/oxel-tool/src/anims.rs (its test module) to owns so the pinned rest positions can be re-measured. docs/demo.png still awaits WP-0017-A1.
- 2026-11-08 23:00 [runner] builder session ran on claude-opus-low
- 2026-11-08 23:00 [runner] builder reported blocked; a re-evaluation decides whether the block is real
- 2026-11-08 23:00 [runner] re-evaluating: its builder reported itself blocked
- 2026-11-08 23:05 [runner] evaluator session ran on claude-opus-high
- 2026-11-08 23:05 [runner] re-evaluation decided revise
- 2026-11-08 23:05 [runner] round 3 started for builder code
- 2026-11-08 23:05 [runner] fresh builder session: the re-evaluation decided 'revise'
- 2026-11-08 23:06 [runner] builder session ran on claude-opus-low
- 2026-11-08 23:06 [runner] the previous builder session on claude-opus-low wrote its handoff (2,515 characters)
- 2026-11-08 23:13 [builder claude-opus-low] Round 3: tool rest positions re-pinned, preview-anim-wave re-blessed, all goldens viewed, docs/demo.png copied via A1, lint and test pass
- 2026-11-08 23:13 [builder claude-opus-low] gait pairs and SPEC done in round 1
- 2026-11-08 23:15 [runner] builder session ran on claude-opus-low
- 2026-11-08 23:15 [runner] verification skipped: the builder's wpo verify passed on this tree (only the WP file changed since)
- 2026-11-08 23:18 [runner] reviewer session ran on claude-opus-high
- 2026-11-08 23:18 [runner] review 1 requested changes: R1-F1
- 2026-11-08 23:18 [runner] round 4 started for builder code
- 2026-11-08 23:18 [runner] continuing builder session 70d32aa4-9b6b-419e-b454-f960b9c5adb8 on claude-opus-low (39,532 tokens of context)
- 2026-11-08 23:18 [builder claude-opus-low] Round 4: Try it commands fixed for R1-F1 and R1-F2
- 2026-11-08 23:20 [runner] builder session ran on claude-opus-low
- 2026-11-08 23:20 [runner] verification skipped: the builder's wpo verify passed on this tree (only the WP file changed since)
- 2026-11-08 23:20 [runner] reviewer session ran on claude-opus-high
- 2026-11-08 23:20 [runner] verified and review passed; done

## Re-evaluation
### After round 1 (claude-opus-high, 2026-11-08 22:56)
The WP file needed fixing, not the builder's work, so I revised it. The builder's block was real: `make test` can't pass inside the old owns.

**Why it was blocked:** the render crate's own tests load the demo's `woman.glb` and copy the demo's carry offsets as constants. Those are the test `hold_pose_grips_the_carried_lamp` in `crates/oxel-render/src/renderer.rs` (around line 2620) and `crates/oxel-render/tests/viewmodel.rs:116`. `bodies.rs` and `attach.rs` in the same tests folder load the body too. The fitted rig moves her resting hand by 8 cm, so those copied values and the render goldens go stale. None of those paths were in owns.

**Ownership:** WP-0018 also owns `crates/oxel-render/**`, but it depends on WP-0017 and hasn't started, so adding these paths here can't clash with it.

**What I changed in the WP file:**
- **Owns:** added `crates/oxel-render/src/renderer.rs` (its test module only, no renderer code) and `crates/oxel-render/tests/**`. I also added `crates/oxel-anim/src/tests.rs`, which loads the woman as well; the builder should touch it only if its tests fail.
- **Note for the next builder** (headed "Re-evaluation note (2026-11-08)"):
  - Keep round 1's work: the rig check, rebuilt body, anims, carry tables, every gait pair, demo goldens and SPEC 9.6.
  - Make the copied offsets match `games/demo/src/carry.rs` exactly, and leave the test tolerances alone.
  - Rewrite the eight render goldens the builder listed, look at each one, and list them in the Handoff.
  - Get `docs/demo.png` through approval WP-0017-A1, which is still unanswered. My fallback note says to use a make target; I didn't check that one exists.
  - Finish with `make lint` and `make test`, and report the old woman's result in the Handoff: she passed, with her worst bone (ring_03_r) 3.5 cm outside the box.

Every acceptance criterion stays as it was.

DECISION: revise
### After round 2 (claude-opus-high, 2026-11-08 23:05)
The WP file was the problem again, not the builder's work, so I revised it.

**Why round 2 was blocked:** I ran the whole workspace on round 2's tree with `--no-fail-fast`. Every crate passes except `oxel-tool`, which has exactly two failures. Both are old values pinned to the woman's unfitted rig, and neither path was in owns:
- **`rest_positions_come_from_the_body`** (`crates/oxel-tool/src/anims.rs:815`) still checks the six rest positions the old rig gave.
- **`animation_strip_matches_golden`** (`crates/oxel-tool/tests/preview.rs:103`) compares against `preview-anim-wave.png`, which the moved joints change.

No active WP owns `oxel-tool`: WP-0011 and WP-0012 are done, and WP-0018 owns only `oxel-render`, the demo's tests, `docs/demo.png` and SPEC. So these paths can be added here without a clash. Since nothing else fails, the next round shouldn't hit a third surprise block.

**What I changed in the WP file:**
- **Owns:** added `crates/oxel-tool/src/anims.rs` (its test module only, no tool code), `crates/oxel-tool/tests/preview.rs` and `crates/oxel-tool/tests/golden/**`.
- **A second re-evaluation note:**
  - Keep all of rounds 1 and 2.
  - Re-measure the six pinned rest positions from the fitted woman, keeping the tolerance (0.0006) and the scaled-body check unchanged, so no check gets weaker.
  - Re-bless only `preview-anim-wave.png`, look at it, and confirm no other preview golden changed.
- **`docs/demo.png`:** my earlier note pointed to a make target, but none exists. The note now gives the command earlier WPs used (`oxel-demo headless --script tour --ticks 540 --shots 539 --display 960x540`, then copy the result). If approval WP-0017-A1 is still unanswered after everything else is done, the builder blocks on that alone.
- **Finish:** `make lint` and `make test` must pass, and every changed golden goes in the Handoff.

Every acceptance criterion stays as it was.

DECISION: revise

## Review
### Review 1, round 3 (claude-opus-high for review, 2026-11-08 23:18)
**Review of WP-0017**

The code is sound. One of the three Try it commands doesn't show the work, and that alone blocks the review.

**What I checked and ran**
- **Tests:** `cargo test -p oxel-demo --test carry`, `cargo test -p oxel-tool` and `cargo test -p oxel-render` all pass, so all of oxel-render (renderer unit tests and every test file) passes.
- **Images:** I looked at `docs/demo.png` and `vm-rest.png`. In both, the hand holds the lantern.
- **Golden list:** `git status` matches the Handoff's list. `preview-anim-wave.png` is the only tool preview golden that changed.
- **`rig_fits`** (`crates/oxel-asset/src/body.rs:396`) has no problems:
  - It can rely on parents coming before children, which `rig()` guarantees at `body.rs:439`.
  - Each bone's position is composed from its scale, rotation and translation.
  - It measures how far each bone sits outside the box on each axis and checks the largest of those against the margin.
  - The error names the bone furthest outside.
  - The two test cases bracket the margin: the 1.24x rig is 3.6 cm out and passes, the 1.3x rig is 12 cm out and fails.
  - It runs at asset-build time, so it doesn't touch simulation determinism.
- **SPEC 9.6:** it says the check uses the full-detail mesh's box, which matches `read_meshes[0]`.
- **Carry test:** it now checks every ordered pair of different gaits.
- **Mirrored offsets:** in the renderer test and `viewmodel.rs` they match `games/demo/src/carry.rs` exactly.
- **Clippy:** the `#[expect(clippy::approx_constant)]` has a valid reason.
- **Not run:** criterion 2's byte-for-byte rebuild. `make bodies` needs Blender and `make anims` isn't a command I'm allowed to run.

FINDING R1-F1 BLOCKING docs/plan/wp/WP-0017-rig-fits-the-body.md:133
  Basis: A Try it command that doesn't show the work. The review prompt says: "Check that the WP's '## Try it' section gives commands that exist and would show the work (a wrong or missing command is BLOCKING)." The command is `cargo test -p oxel-asset rig`, and I ran it. Its output: "running 1 test … test result: ok. 1 passed; 0 failed; 0 ignored; 0 measured; 48 filtered out". The one test it runs is `library::tests::locations_skip_comments_and_find_the_right_occurrence`, which matches only because "right" contains "rig".
  Problem: The rig check is tested in `body::tests::lods_and_tolerances` and `body::tests::every_check_names_the_file_and_place`. Neither name contains "rig", so the command skips both. The comment on that line says "1.3x skeleton fails naming the bone, woman passes", but the command shows neither. The woman passing is shown by the demo's `build.rs` asset compile, not by any oxel-asset test.
  Fix: Change the line to `cargo test -p oxel-asset body::tests` and add a line such as `cargo build -p oxel-demo`, since the demo build compiles the woman through the check. Alternatively, put the 1.3x and 1.24x cases in a test named `rig_*`.

FINDING R1-F2 NON-BLOCKING docs/plan/wp/WP-0017-rig-fits-the-body.md:135
  Basis: The Try it note must be accurate when someone runs it.
  Problem: `make bodies && make anims && git status --short games/demo` is described as "nothing changes". On the current tree, which isn't committed yet, `git status` already lists every `games/demo` file the WP changed. So the output only shows "nothing changes" after wpo commits. Before that, it can't tell a reproducible rebuild from a non-reproducible one.
  Fix: Use `git diff --stat` before and after the rebuild, or say the command assumes the WP is committed.

FINDING R1-F3 NON-BLOCKING crates/oxel-asset/src/body.rs:21
  Basis: The margin's stated purpose versus the demo's own result.
  Problem: The unfitted demo woman passed the check: her worst bone, ring_03_r, is 3.5 cm outside the box. A 5 cm box margin only catches gross mismatches, like barrow's 1.3x rig, and not a rig fitted to a body near MPFB's default. The doc comment and SPEC say this indirectly. The Handoff's reason ("skin thickness at joints like finger tips") differs from the code comment's reason ("fitting and rounding error").
  Fix: None required. If you want, align the Handoff's wording with the code comment.

VERDICT: CHANGES_REQUESTED
### Review 2, round 4 (claude-opus-high for review, 2026-11-08 23:20)
RULING R1-F1 RESOLVED: The Try it section now runs `cargo test -p oxel-asset body::tests` (`docs/plan/wp/WP-0017-rig-fits-the-body.md:179`). I ran it and it passed 5 of 5. That includes `body::tests::lods_and_tolerances`, which covers the 1.24x rig passing inside the margin, and `body::tests::every_check_names_the_file_and_place`, which covers the 1.3x rig failing with the error naming bone "child". The new line `cargo build -p oxel-demo` (line 180) is a real command. My permissions don't allow `cargo build`, so I ran `cargo check -p oxel-demo`, which runs the same build script. It recompiled oxel-demo and finished cleanly. That build script calls `oxel_asset::build::compile("assets")` (`games/demo/build.rs:4`), which sends the woman through `read` and `rig_fits`, so she passes the check.

Review 1 marked R1-F2 NON-BLOCKING, so it is not in the open ledger. Line 182 now says "once merged", which fixes its wording problem.

**New findings:** none.

**What I checked this round:**
- **Diff since review 1:** only the WP file changed (the runner log says so). The code, goldens, assets and `docs/demo.png` are the same ones review 1 checked and passed, so I didn't re-review them.
- **`git status --short`:** it lists the same 40 changed paths the diff brief gives. Nothing is untracked, and there are no changes to README.md or Cargo.lock.
- **Try it, line 181:** `cargo test -p oxel-demo --test carry` is unchanged from review 1, which ran it and saw it pass.
- **Try it, line 182:** it still needs Blender (`make bodies`), so I didn't run it. Review 1 gave the same caveat.

VERDICT: PASS

## Try it
```
cargo test -p oxel-asset body::tests # rig-fits-mesh check: 1.3x skeleton fails naming the bone, 1.24x passes
cargo build -p oxel-demo             # the build script compiles the woman through the check: she passes
cargo test -p oxel-demo --test carry # every ordered gait pair, hand within 6 cm
make bodies && make anims && git status --short games/demo   # once merged, nothing changes: byte-identical rebuild
```
Look at `docs/demo.png`: the woman holds the lantern in her hand.

## Handoff
- Rig check: `RIG_MARGIN` 5 cm in `crates/oxel-asset/src/body.rs` (covers skin thickness at joints like finger tips without hiding a mis-sized rig); SPEC 9.6 documents it.
- Old woman (unfitted rig): PASSED, worst bone ring_03_r at (0.554, 0.973, -0.180), 3.5 cm outside the box (-0.519,0,-0.205)..(0.519,1.700,0.205). Rebuilt woman (`detailed_helpers=True`): every bone inside the box.
- `make bodies`/`make anims` byte-identical over two runs; carry tables and offsets re-measured; carry test over every ordered gait pair, worst 1.01 cm.
- Mirrored offsets in `renderer.rs` hold-pose test and `tests/viewmodel.rs` match `games/demo/src/carry.rs` exactly; tolerances unchanged.
- `rest_positions_come_from_the_body` re-pinned to the fitted woman (hip [0.870,0.089], knee [0.476,0.057], ankle [0.073,0.076], ball [0.012,-0.040], upper (-0.167,-0.183,-0.004), lower (-0.117,-0.128,-0.144)); tol 0.0006 and the scaled-body half unchanged.
- Changed goldens, all viewed: render body-crossfade, body-mid, body-near, body-raise-20, body-raise-40, body-shadow, vm-close-wall, vm-rest, vm-turn-0, vm-turn-1, vm-walk, vm-wall; demo tour-000/120/200/349/359/400/539/580/600/604/640/720; tool preview-anim-wave only (no other preview golden changed). `docs/demo.png` copied via WP-0017-A1 and viewed.
- `make lint` and `make test` pass.
