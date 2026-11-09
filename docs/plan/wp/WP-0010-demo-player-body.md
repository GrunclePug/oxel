---
id: WP-0010
title: Make the demo's player an animated woman
milestone: M2
lane: m2
status: done
depends_on: [WP-0009, WP-0011]
builder: code-hard
reviewer: review
owns: [games/demo/**, docs/demo.png, README.md, crates/oxel-tool/tests/preview.rs, crates/oxel-tool/tests/golden/preview-model-figure.png]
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
- **Re-evaluation note (2026-11-08).** Round 1's block is real: removing the box figure, as criterion 4 asks, breaks `crates/oxel-tool/tests/preview.rs`, which was outside owns. No active WP owns it (WP-0011 is done), so owns now includes `crates/oxel-tool/tests/preview.rs` and `crates/oxel-tool/tests/golden/preview-model-figure.png`. The rest of the work is done; don't redo it. Fix only that test file: drop `model/figure` from `previews_match_goldens` and delete `preview-model-figure.png`; have `edge_assets` skip kind directories the demo no longer has (`skeleton`); for the case that expects "a hand-written skeleton that no body is rigged to", write a small skeleton (`skeleton/<name>.ron`) and an animation on it into the temporary assets and preview that animation, not `anim/walk`. Keep every other preview check as it is, and don't touch `crates/oxel-tool/src`. If `animation_strip_matches_golden` or `preview-anim-wave.png` still fails after that, report the failure rather than regenerating goldens outside owns. Then tick the "Draw the player as the body" step, which the log shows is done, and run `make lint`, `make test` and the Verify block.

## Deliverables
- The player drawn as the woman with gait-driven, crossfaded animations; the four animation files; the box figure, its skeleton and its walk animation removed.
- The tour script extended with walk and sprint; updated goldens and `docs/demo.png`; the crawl report's numbers in the Handoff.

## Steps
- [x] Write the four animations; check each strip with `oxel preview`.
- [x] Draw the player as the body; choose and crossfade clips by gait.
- [x] Remove the box figure; extend the tour; rewrite goldens; regenerate `docs/demo.png`.
- [x] Run `make crawl-tour`; record the numbers.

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
- 2026-11-08 17:30 [runner] round 1 started for builder code-hard
- 2026-11-08 17:40 [builder claude-opus-medium] idle, walk, run and sprint written on skeleton/woman by games/demo/anims/gen_anims.py; tests/anims.rs checks loops and strides (walk 1.584, run 3.460, sprint 5.893 m/s planted foot speed); strips checked; next draw the player as the body
- 2026-11-08 17:47 [builder claude-opus-medium] player drawn skinned as the woman, clip by gait with 8 tick crossfade; figure model and skeleton removed; tour extended to 720 ticks with third person walk and sprint; goldens and docs/demo.png regenerated; next crawl-tour. Note: crates/oxel-tool/tests/preview.rs (not owned) still previews model/figure, expects anim/walk on a hand-written skeleton and reads assets/skeleton, so 3 preview tests fail
- 2026-11-08 17:50 [builder claude-opus-medium] crawl-tour anchored 7.1531 crawl 0.4553 shimmer vs naive 8.1965 and 0.4814 over 720 frames; lint clean, oxel-demo tests pass. BLOCKED: criterion 4 needs make test green, but crates/oxel-tool/tests/preview.rs (not in owns) previews model/figure, expects anim/walk on a hand-written skeleton and reads the removed assets/skeleton dir, so 3 preview tests fail. Needs owns extended to crates/oxel-tool/tests/preview.rs and crates/oxel-tool/tests/golden/preview-model-figure.png (delete), or a follow-up WP; the fix is described in the Handoff
- 2026-11-08 17:50 [runner] builder session ran on claude-opus-medium
- 2026-11-08 17:50 [runner] builder reported blocked; a re-evaluation decides whether the block is real
- 2026-11-08 17:50 [runner] re-evaluating: its builder reported itself blocked
- 2026-11-08 17:51 [runner] evaluator session ran on claude-opus-high
- 2026-11-08 17:51 [runner] re-evaluation decided revise
- 2026-11-08 17:51 [runner] round 2 started for builder code-hard
- 2026-11-08 17:51 [runner] fresh builder session: the re-evaluation decided 'revise'
- 2026-11-08 17:51 [runner] builder session ran on claude-opus-medium
- 2026-11-08 17:51 [runner] the previous builder session on claude-opus-medium wrote its handoff (2,889 characters)
- 2026-11-08 17:52 [builder claude-opus-medium] preview.rs fixed: model/figure dropped, edge_assets skips missing kind dirs, hand-written skeleton case uses a temp skeleton/stick and anim/stick_bob; preview tests pass; next delete the figure golden (approval asked) and run make lint and make test
- 2026-11-08 17:55 [builder claude-opus-medium] figure preview golden deleted; make lint clean and make test green; handoff updated; running verify
- 2026-11-08 17:57 [runner] builder session ran on claude-opus-medium
- 2026-11-08 17:57 [runner] verification skipped: the builder's wpo verify passed on this tree (only the WP file changed since)
- 2026-11-08 18:00 [runner] reviewer session ran on claude-opus-high
- 2026-11-08 18:00 [runner] review 1 requested changes: R1-F1
- 2026-11-08 18:00 [runner] round 3 started for builder code-hard
- 2026-11-08 18:00 [runner] continuing builder session 4347b0e7-e2dc-4e2e-8a88-1d28ff35b98b on claude-opus-medium (39,810 tokens of context)
- 2026-11-08 18:00 [builder claude-opus-medium] R1-F1 fixed: Try it uses make run ARGS=play; R1-F2 also taken: edge_assets skips only NotFound; preview tests pass
- 2026-11-08 18:02 [runner] builder session ran on claude-opus-medium
- 2026-11-08 18:02 [runner] verification skipped: the builder's wpo verify passed on this tree (only the WP file changed since)
- 2026-11-08 18:04 [runner] reviewer session ran on claude-opus-high
- 2026-11-08 18:04 [runner] verified and review passed; done

## Re-evaluation
### After round 1 (claude-opus-high, 2026-11-08 17:51)
The builder's block is real, so I'm revising the WP file rather than sending it back unchanged.

**Why it's blocked:** criterion 4 asks for the box figure to be removed and for `make test` to pass. Removing it breaks `crates/oxel-tool/tests/preview.rs`, which was outside the WP's owns:
- `previews_match_goldens` still previews `model/figure`.
- `edge_assets` reads the `assets/skeleton` directory, which no longer exists. This also makes `animation_strip_matches_golden` fail.
- One edge case expects `anim/walk` to fail with "a hand-written skeleton that no body is rigged to".

No active WP owns that path: WP-0011, which owned `crates/oxel-tool/**`, is done. So the path can be added to this WP's owns.

**State of the work:** the rest is done and measured. That covers the four animations, the stride test (within 1.7% of each gait speed), the skinned player with crossfades, the 720-tick tour with its goldens and `docs/demo.png`, and the crawl report (anchored 7.15% crawl and 0.455% shimmer, against 8.20% and 0.481% for naive). `make lint` passes, and so does `cargo test -p oxel-demo`.

**What I changed in the WP file:**
- **Owns:** added `crates/oxel-tool/tests/preview.rs` and `crates/oxel-tool/tests/golden/preview-model-figure.png`.
- **Context note** ("Re-evaluation note (2026-11-08)"): the next builder fixes only that test file and doesn't redo the finished work.
  - Drop `model/figure` from the golden list and delete its golden image.
  - Make `edge_assets` skip kind directories the demo no longer has.
  - Rewrite the hand-written-skeleton case to use a small skeleton and an animation on it, written into the temporary assets.
  - Leave `crates/oxel-tool/src` alone.
  - If `preview-anim-wave.png` still fails after these changes, report it rather than regenerating goldens outside owns.
  - Tick the "Draw the player as the body" step, which the log shows is done.
  - Run `make lint`, `make test` and the Verify block.

The goal and every acceptance criterion are unchanged.

DECISION: revise

## Review
### Review 1, round 2 (claude-opus-high for review, 2026-11-08 18:00)
I found one blocking problem: the Try it section's `make run` command doesn't start the game. Everything else holds up.

FINDING R1-F1 BLOCKING docs/plan/wp/WP-0010-demo-player-body.md:296
  Basis: a Try it command that fails: `make run` (the review rule says "a wrong or missing command is BLOCKING").
  Problem: `make run` runs `cargo run -p oxel-demo -- $(ARGS)` (`Makefile:26`), and `config.mk` gives `ARGS` no default. `oxel-demo` requires a subcommand (`crates/oxel-app/src/cli.rs:16`, `command: Command`, not optional). Running `target/release/oxel-demo` with no arguments only prints `Usage: oxel-demo <COMMAND> ... play | replay | headless` and exits, so no window opens and none of the third-person gait checks the line describes can be done. The README's own line says to pass arguments with `ARGS="..."` (`README.md:172`).
  Fix: change the line to `make run ARGS=play`, keeping its comment.

FINDING R1-F2 NON-BLOCKING crates/oxel-tool/tests/preview.rs:114
  Basis: `let Ok(entries) = std::fs::read_dir(...) else { continue; }` treats every error as "the demo has no directory of this kind", not just a missing directory.
  Problem: if a kind directory exists but can't be read, the temporary assets silently lose that kind. The edge cases would then fail on a different error than the one they are meant to test.
  Fix: skip only when `e.kind() == std::io::ErrorKind::NotFound`, and panic on any other error.

FINDING R1-F3 NON-BLOCKING games/demo/anims/gen_anims.py:1
  Basis: `~/code/rust/CLAUDE.md`: "If a command will be needed more than once, add a make target for it." The script is meant to be rerun whenever the body or the gait speeds change.
  Problem: the only way to run it is the docstring (`python games/demo/anims/gen_anims.py` from the repository root). I didn't run it, because it overwrites the committed `.ron` files. So it's unconfirmed that it reproduces them byte for byte.
  Fix: add a `make anims` target in a later WP that owns the `Makefile`, next to `make bodies`.

ORCHESTRATOR: the `Makefile` isn't in this WP's owns. If `gen_anims.py` should get a make target (R1-F3), it belongs in a follow-up WP or a wider owns.

What I checked and found no problem with:
- **Criterion 1**: met.
  - `gait_anim` maps the four gaits to their clips (`games/demo/src/lib.rs:67`).
  - `step_player` calls `play(Clip::new(anim, tick + 1), ANIM_FADE)` only when the clip changes (`games/demo/src/lib.rs:382`).
  - `extract` draws the player skinned as `body::WOMAN`, with `SHADOW_ONLY` kept for first person.
  - The renderer ignores `model` for skinned instances (`crates/oxel-render/src/renderer.rs:710`), so `ModelId(0)` is harmless.
  - Ctrl, Shift and C are bound (`games/demo/src/lib.rs:21-33`).
  - I looked at the goldens: 359 is idle, 400 run, 580 walk, 604 the walk-to-sprint fade, 640 sprint, and `docs/demo.png` is 960x540 (539 scaled 3x). The woman is clearly drawn in each.
  - The `tour-720.ron` anim state (idle at 661, run at 662, fade 8) and stamina 95.83 match the script.
- **Criterion 2**: met. `cargo test -p oxel-demo --test anims` passes 3 of 3. Its printed numbers match the Handoff: walk 1.584 m/s, run 3.460 m/s, sprint 5.893 m/s, planted for 59%, 28% and 21% of each cycle. Each track starts at tick 0 and repeats its first key at `length`.
- **Criterion 3**: I didn't rerun `make crawl-tour`. The runner's Verify run passed it, and the Handoff's numbers meet the SPEC 8.6 translation target.
- **Criterion 4**: met. `git grep` finds no `model/figure`, `skeleton/figure`, `FIGURE` or `tour-600` reference outside `docs/plan`. `cargo test -p oxel-demo --lib` passes 3 of 3, and `cargo test -p oxel-tool --test preview` passes 3 of 3 with `preview-anim-wave.png` unchanged.
- **Determinism**: the new simulation code uses only ticks and the gait enum. There is no `HashMap`, no wall-clock time and no std float functions in the simulation, and the tour runs twice before comparing against the goldens.
- **README**: only changes that follow from this work (the feature line, the 720-tick dump, the `anim/run` preview example).
- **Cargo.lock**: only the `oxel-anim` line that the new dev-dependency in `games/demo/Cargo.toml` requires.
- **Other Try it commands**: `make preview ASSET=anim/walk` exists and writes to `target/preview/`; `make crawl-tour` exists.

VERDICT: CHANGES_REQUESTED
### Review 2, round 3 (claude-opus-high for review, 2026-11-08 18:04)
RULING R1-F1 RESOLVED: The Try it line at `docs/plan/wp/WP-0010-demo-player-body.md:153` now reads `make run ARGS=play`, with its comment unchanged. `make run` passes `$(ARGS)` through to `cargo run -p oxel-demo` (`Makefile:26`). `play` exists (`crates/oxel-app/src/cli.rs:23`), and `target/debug/oxel-demo play --help` shows it needs no arguments: every `PlayArgs` field has a default or is optional. The keys the comment names are bound in `games/demo/src/lib.rs:20-33`: C for the camera, W, Ctrl for walk and Shift for sprint. I did not open a window, because the brief rules that out in the live session.

Findings from review 1 that were already settled:
- **R1-F2 (non-blocking) is fixed.** `edge_assets` now skips only `ErrorKind::NotFound` and panics on any other read error (`crates/oxel-tool/tests/preview.rs:114-118`).
- **R1-F3 (non-blocking) is unchanged.** It is still a matter for a follow-up WP that owns the `Makefile`, as review 1's orchestrator note said.

What I checked and found no problem with:
- **`crates/oxel-tool/tests/preview.rs`** follows the re-evaluation note:
  - `model/figure` is out of `previews_match_goldens`, and its golden is deleted (staged `D`).
  - The edge case for "a hand-written skeleton that no body is rigged to" now writes `skeleton/stick.ron` and `anim/stick_bob.ron` into the temporary assets and previews `anim/stick_bob`.
  - Every other preview check is unchanged.
  - `git diff --stat b6a7b4a5d0cd -- crates/oxel-tool/src Makefile config.mk` is empty, so the tool's source is untouched.
  - `cargo test -p oxel-tool --test preview` passes 3 of 3, including `previews_match_goldens` and `edge_cases_render_or_fail_cleanly`, with `preview-anim-wave.png` not re-blessed.
- **Criteria 1 and 2:** `cargo test -p oxel-demo` passes 3 unit, 3 anims, 2 headless and 2 record tests.
- **Crossfade logic:** I re-read the `games/demo/src/lib.rs` diff:
  - `gait_anim` covers all four gaits.
  - `step_player` crossfades only when the clip changes, starting the new clip at `sim.tick + 1`.
  - `extract` draws the player as `Skinned { body: WOMAN, anim }`.
  - The test checks the clip, start, fade and previous clip for each change, and that the state holds while the gait holds.
  - The new simulation code adds no `HashMap`, wall-clock time or std float functions.
- **Lint:** `cargo clippy -p oxel-demo -p oxel-tool --all-targets --locked -- -D warnings` is clean.
- **Not rerun:** `make crawl-tour` and the full `make test`. The runner's Verify run passed, review 1 checked the rest of the diff, and only the WP file and `preview.rs` changed since.

No new findings.

VERDICT: PASS

## Try it

```
make preview ASSET=anim/walk     # also anim/idle, anim/run, anim/sprint: strips in target/preview/
make run ARGS=play               # C for third person; hold W to run, W+Ctrl to walk, W+Shift to sprint, let go to idle
make crawl-tour                  # anchored crawl and shimmer no worse than naive, shimmer under 0.75%
```

Look for: in third person the player is the woman; standing she breathes with her arms at her sides, and each gait has its own cycle, blending over about 8 ticks when the gait changes. Her feet hold still on the floor instead of sliding. In first person her body is not drawn, but her shadow is.

## Handoff

- **Animations:** `games/demo/assets/anim/{idle,walk,run,sprint}.ron` on `skeleton/woman`, written by `games/demo/anims/gen_anims.py` (run from the repository root; the docstring explains it). Legs use planar two-bone IK, so the ball of the planted foot moves back at the gait speed. The heel lifts before toe-off, the hips bob, and the arms swing against the legs. Run and sprint have a flight phase and a forward lean. Idle is a 3 s breath with the arms lowered from the A-pose. Lengths: idle 180, walk 48, run 40, sprint 34 ticks. I looked at every strip; run and sprint started out squatting too deep at mid-stance, so I shortened ground contact.
- **Criterion 2:** `games/demo/tests/anims.rs`. `every_animation_loops_seamlessly` checks that each track's first key is repeated at `length` and that the pose just before the loop point equals the pose at 0. `strides_match_the_gait_speeds` samples the `ball_l`/`ball_r` bones through `oxel-anim` at 8 samples a tick over one cycle. While a ball is within 3 mm of the ground, it measures how fast the ball moves back, and the test fails outside 15% of `Gaits::default()`. Measured: walk 1.584 m/s for 1.6 (stride 1.268 m for 1.280), run 3.460 for 3.5 (2.306 for 2.333), sprint 5.893 for 6.0 (3.339 for 3.400). The feet are planted for 59%, 28% and 21% of each cycle. `idle_keeps_the_feet_still_and_above_ground` checks that idle feet move less than 1 mm and no gait puts a ball more than 1 cm below rest. `oxel-anim` is a new dev-dependency of the demo (a workspace crate).
- **Criterion 1:** `Player` carries an `AnimState`. `step_player` maps `walker.gait` to a clip (`gait_anim`) and, on a change, calls `play` with the clip starting at the tick this step produces and `ANIM_FADE = 8`. `extract` draws the player as `Skinned { body: WOMAN, anim }`: `SHADOW_ONLY` in first person, as before. The unit test `each_gait_plays_its_clip_with_a_crossfade` walks idle -> walk -> run -> sprint -> idle and checks each clip, start, fade and previous clip, that the state holds while the gait holds, and that the snapshot carries it. Each case is checked against the clip it should play, so a wrong mapping fails.
- **Tour:** 720 ticks now. After the camera swing it adds a third-person walk (540-599, Forward+Walk) and a sprint (600-659, Forward+Sprint), then goes back to first person and strafes. The sprint is unobstructed: it covers 2.97 m in 30 ticks. Shots: 0, 120, 200, 349, 359 (idle), 400 (run), 539 (idle, camera swing), 580 (walk), 600 (walk), 604 (walk to sprint fade), 640 (sprint), 720. I looked at each one. The golden dump is now `tour-720.ron` (`tour-600.ron` removed). `docs/demo.png` is the `--display 960x540` frame at tick 539. The README has an animated-characters feature line, the 720-tick dump example, and points `oxel preview` at `anim/run`.
- **Criterion 3, `make crawl-tour`** (lavapipe, 720 frames; the metric masks the moving body):

  | run      | crawl% | shimmer% | rebases | crawling |
  |----------|--------|----------|---------|----------|
  | anchored | 7.1531 | 0.4553   | 70      | 594      |
  | naive    | 8.1965 | 0.4814   | 0       | 690      |

  Anchored is no worse than surface-stable shading, and shimmer is under the 0.75% translation ceiling. `measuring_leaves_the_simulation_alone` still finds 0 changed pixels while standing still.
- **Criterion 4:** I removed the figure model and skeleton. `walk.ron` is now the woman's walk. Nothing under `games/demo`, the README or the preview tests refers to the figure. `make lint` is clean, and `cargo test -p oxel-demo` passes (3 unit, 3 anim, 2 headless, 2 record).
- **Round 2, `crates/oxel-tool/tests/preview.rs`:** `model/figure` is out of `previews_match_goldens`, and `preview-model-figure.png` is deleted. `edge_assets` now skips kind directories the demo lacks (`skeleton`). The hand-written-skeleton case writes `skeleton/stick.ron` (root and hips) and `anim/stick_bob.ron` on it into the temporary assets, then expects `anim/stick_bob` to fail with "a hand-written skeleton that no body is rigged to". `crates/oxel-tool/src` is untouched. `cargo test -p oxel-tool --test preview` passes 3 of 3, and `preview-anim-wave.png` matches without being re-blessed. `make lint` is clean and every suite in `make test` passes.
