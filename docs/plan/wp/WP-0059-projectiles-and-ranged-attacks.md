---
id: WP-0059
title: Fly projectiles and fire ranged attacks
milestone: M4
lane: play
status: done
depends_on: []
builder: code-hard
reviewer: review
owns: [crates/oxel-physics/**, crates/oxel-core/src/combat.rs, crates/oxel-core/src/snapshot.rs, crates/oxel-core/src/lib.rs, crates/oxel-core/tests/**, games/demo/**, SPEC.md, README.md, docs/**]
delegate: none
mode: single
skills: []
---

## Goal
A game can fire a projectile, such as an arrow, a thrown spear or a bolt: it flies on a ballistic arc at the fixed tick, hits the world or a character deterministically, deals its damage through `Damages`, and either sticks where it hit or drops. A bow's draw (how long it was held) sets the launch speed. Every game that fights at range uses this.

## Context
- SPEC 5.16, hits, health and melee: hit capsules, `ray_cast`/`shape_cast` with `HitFilter`, `Damages` and its ordering, swings. Projectiles are the ranged counterpart: "swords, arrows and creatures now, and guns later through the same ray casts".
- **Projectile.** A component: position, velocity, gravity scale, drag, a radius (0 for a ray), an optional source to leave out of hits, a lifetime, and a damage payload the game defines (an amount at least, and an opaque game tag). Each tick it moves along its arc as a swept cast (ray or sphere) from where it was to where it is, so a fast projectile never tunnels through a thin wall or a capsule. On a hit it records an event (target, point, normal, the projectile's speed and direction) and the game decides what follows; the default is to push the damage and stop, sticking to the world (a `Stuck` state with its position and orientation, so an arrow stays in a wall and is drawn there) or despawning on a character. Several projectiles hitting in one tick resolve in key order, so results are the same on every run.
- **Draw and release.** A small helper for held weapons: a `Draw` that counts ticks held up to a full draw, gives a launch speed curve between a minimum and a maximum, and can be cancelled. Aim comes from the camera rig (5.13) or a heading and pitch; the helper returns the launch direction and position from a hand or eye offset the game gives.
- **Snapshot.** Projectiles in flight and stuck ones appear as instances of the game's model, oriented along their velocity (or as they stuck), so the renderer needs nothing new. Check that and say so.
- **Saves and dumps.** Projectiles register with the save registry (5.20) and appear in dumps.
- **Demo.** A bow-like test weapon in the demo (any simple model), a scripted shot into a wall where it sticks, and one into a target dummy with health, with goldens.

**Review note (coordinator, 2026-11-12).** The full `make test` runs once in the integration gate before the merge. Reviewers don't run it (it takes about 25 minutes), and no session ends its turn while a command it started is still running: run focused tests in the foreground and finish the review in the same turn.

## Deliverables
- The projectile component and its system, hit events, sticking; the draw helper.
- Saves, dumps, unit tests, a demo script and goldens, SPEC 5.16 and README updates.

## Steps
- [x] Projectile flight as swept casts; hit events; damage; sticking and despawning.
- [x] Draw and release helper.
- [x] Saves and dumps.
- [x] Demo weapon, script and goldens; look at every shot.
- [x] SPEC and README.

## Acceptance criteria
1. Unit tests: a projectile fired level at a known speed with gravity lands within 1 cm of the analytic arc at fixed ticks; one fast enough to cross a 5 cm wall in one tick still hits it; one fired from inside its source's capsule does not hit its source.
2. Two projectiles hitting the same target in one tick apply damage in a stated, tested order; identical runs give identical dumps.
3. A stuck arrow stays where and how it hit across ticks and through a save and load; a save mid-flight loads and replays to identical dumps.
4. The draw helper gives the minimum speed on a tap, the maximum at full draw, and a monotone curve between (tested).
5. The demo's shots render against goldens and the Handoff says you looked at each. Existing goldens and pinned dumps are unchanged. `make lint` and `make test` pass.

## Verify
```
make lint
make test
make build
```

## Out of scope
- Hostile behaviour (WP-0060), weapon stats, ammunition in inventories (the game uses items, 5.18), trails or effects.
- Any game's content.

## Progress log
- 2026-11-12 19:36 [runner] round 1 started for builder code-hard
- 2026-11-12 19:40 [builder gpt-sol-high] Implemented swept flight, key-ordered default damage response, sticking, draw helper, save registration and dumps. Six focused projectile tests pass including analytic arc, thin wall, source exclusion, damage order and save replay. Demo integration next.
- 2026-11-12 19:40 [builder gpt-sol-high] Draw tap, full draw, monotonic speed, cancellation and launch frame tests pass.
- 2026-11-12 19:40 [builder gpt-sol-high] Mid-flight and stuck save round trips replay to identical dumps in focused tests.
- 2026-11-12 19:44 [builder gpt-sol-high] Demo script confirms a persistent partition impact and target health 75 after the second shot. First capture test failed only because its health assertion omitted RON whitespace; corrected. Generating the four focused goldens and checking save replay next.
- 2026-11-12 19:45 [builder gpt-sol-high] Inspected all four new ranged goldens. Documented renderer instance reuse and demo controls. Save integration exposed missing physics registry registration in Demo; fixed. Focused replay is rerunning.
- 2026-11-12 19:45 [builder gpt-sol-high] SPEC and README cover flight, ordering, saves, draw controls and the scripted shots.
- 2026-11-12 19:46 [builder gpt-sol-high] Focused ranged headless test passed in 94.71 seconds: four goldens and frame-by-frame save replay from ticks 63, 90 and 162. All four shots inspected. Full WPO verification running.
- 2026-11-12 19:48 [builder gpt-sol-high] WPO verify passed and set review status. Reported passes: make lint, make build, fmt check and workspace clippy. Full make test is configured as verify_workspace and deferred by the gate; focused physics and ranged golden/save replay tests passed. Existing golden images and pinned dumps have no diff.
- 2026-11-12 19:49 [runner] builder session ran on gpt-sol-high
- 2026-11-12 19:49 [runner] verification skipped: the builder's wpo verify passed on this tree (only the WP file changed since)
- 2026-11-12 19:49 [runner] independent review: routes of gpt models are left out (the builder's)
- 2026-11-12 19:53 [runner] reviewer session ran on claude-opus-high
- 2026-11-12 19:53 [runner] reviewer gave no verdict; left in review for a human
- 2026-11-12 19:53 [runner] status is review; re-verifying and re-reviewing without a builder session
- 2026-11-12 19:53 [runner] verification skipped: the builder's wpo verify passed on this tree (only the WP file changed since)
- 2026-11-12 19:53 [runner] independent review: routes of gpt models are left out (the builder's)
- 2026-11-12 20:01 [runner] reviewer session ran on claude-opus-high
- 2026-11-12 20:01 [runner] review 1 requested changes: R1-F1
- 2026-11-12 20:01 [runner] round 2 started for builder code-hard
- 2026-11-12 20:03 [builder gpt-sol-high] Fixed camera-mode bow extraction and added draw-release third-person persistence and first-person return regression coverage; focused test passes. Restored foliage default target, corrected melee comment and README, removed stale 19:53 review. Tightened wall-impact golden to exact pixels because the arrow is end-on; checking existing references and save replay next.
- 2026-11-12 20:04 [builder gpt-sol-high] All 24 demo library tests pass, including the camera regression and existing lantern visibility checks. Inspected all four unchanged ranged goldens. Wall impact now requires exact pixels; ranged golden and save replay test remains in progress.
- 2026-11-12 20:05 [builder gpt-sol-high] Round 2 focused verification passed: 24 demo library tests and ranged golden/save replay in 86.35 seconds, including exact wall pixels. R1-F1 answered fixed; remaining review cleanups and stale-entry removal recorded in Handoff. Running required WPO verification; full make test stays in integration gate.
- 2026-11-12 20:06 [builder gpt-sol-high] WPO verify passed and set review status: make lint, make build, fmt check and workspace clippy passed. Rustfmt fixed the regression test formatting. Full make test remains deferred to the integration gate. No commands remain running.
- 2026-11-12 20:06 [runner] builder session ran on gpt-sol-high
- 2026-11-12 20:06 [runner] verification skipped: the builder's wpo verify passed on this tree (only the WP file changed since)
- 2026-11-12 20:06 [runner] independent review: routes of gpt models are left out (the builder's)
- 2026-11-12 20:09 [runner] reviewer session ran on claude-opus-high
- 2026-11-12 20:09 [runner] review 2 requested changes: R2-F1
- 2026-11-12 20:09 [runner] re-evaluating: 2 rounds failed since the last re-evaluation
- 2026-11-12 20:11 [runner] evaluator session ran on gpt-sol-xhigh
- 2026-11-12 20:11 [runner] re-evaluation decided continue
- 2026-11-12 20:11 [runner] round 3 started for builder code-hard
- 2026-11-12 20:12 [builder gpt-sol-high] Round 3 restored wall golden channel tolerance to 8, retained zero differing-pixel fraction, updated comment and handoff, and answered R2-F1 fixed. Running focused ranged golden and save replay test.
- 2026-11-12 20:14 [builder gpt-sol-high] Round 3 focused ranged golden and save replay test passed: 1 passed, 0 failed in 68.77 seconds with channel 8 and max_fraction 0.0. References unchanged. Running WPO verification; full make test remains deferred to integration.
- 2026-11-12 20:14 [builder gpt-sol-high] Round 3 WPO verify passed and set review status. make lint, make build, fmt check and workspace clippy passed. Full make test remains deferred to integration. No commands remain running.
- 2026-11-12 20:15 [runner] builder session ran on gpt-sol-high
- 2026-11-12 20:15 [runner] verification skipped: the builder's wpo verify passed on this tree (only the WP file changed since)
- 2026-11-12 20:15 [runner] independent review: routes of gpt models are left out (the builder's)
- 2026-11-12 20:17 [runner] reviewer session ran on claude-opus-high
- 2026-11-12 20:17 [runner] verified and review passed; done

## Re-evaluation
### After round 2 (gpt-sol-xhigh, 2026-11-12 20:11)
The failures are converging. R1-F1 is resolved; R2-F1 is a separate regression introduced while tightening the wall-image check.

R2-F1 is supported by SPEC §11. The next builder should restore `channel: 8`, retain `max_fraction: 0.0` to detect the tiny arrow, update the exact-pixel comment and handoff, then rerun the focused ranged golden/save-replay test and WPO verification. R2-F2 remains non-blocking.

Verification logs confirm lint, formatting, clippy and release build passed. Full `make test` remains deferred to integration. No files changed or tests rerun during this evaluation.

DECISION: continue

## Review
### Review 1, round 1 (claude-opus-high for review, 2026-11-12 20:01)
No findings were open in the ledger, so there is nothing to rule on.

FINDING R1-F1 BLOCKING games/demo/src/ranged.rs:126
  Basis: The approved design is broken, and I reproduced it on the real code path. SPEC.md:429 says, verbatim: "In third person, the body is drawn and there's no viewmodel." The demo's own test asserts the same thing at games/demo/src/lib.rs:1525: `assert!(snap.viewmodel.is_empty());`.
  How I reproduced it: two scratch scripts, each 60 ticks. One holds `Bow` on ticks 2 to 4, then presses `Camera` on tick 10. The other presses only `Camera` on tick 10. I ran `target/release/oxel-demo headless --adapter software --script <script> --shots 60`. In the bow run's third-person frame, the bow (oak limb and teal string) floats in camera space at the right edge of the screen, away from her body. In the run without the bow, that part of the frame is empty.
  Problem: `ranged::extract` adds the `BOW` viewmodel instance whenever a `Bow` entity exists, whatever the camera mode. After the first use, the bow is stuck to the screen in third person for the rest of the session.
  Fix: Add the bow to `out.viewmodel` only in first person, the way the lantern block at lib.rs:1104 does (`fade == 0 && first_person`). Pass that flag into `ranged::extract`, or add the bow from that block. Show nothing in third person, or attach the bow to her hand.

FINDING R1-F2 NON-BLOCKING games/demo/Makefile:2
  Basis: I reproduced a changed default target. `make -C games/demo -n` now prints `OXEL_BLESS=1 cargo test -p oxel-demo --test headless ranged_shots_match_goldens_and_load -- --nocapture`. Before this change, a bare `make` in games/demo ran `foliage`.
  Problem: `ranged-goldens` was put above `foliage`, so it became the Makefile's first target. Running `make` with no target now silently rewrites the four ranged goldens.
  Fix: Move the `.PHONY: ranged-goldens` line and its rule below the existing targets, or add the name to the existing `.PHONY` line and put the rule after `foliage`.

FINDING R1-F3 NON-BLOCKING games/demo/tests/golden/ranged-090.png
  Basis: The wall-impact golden barely shows the impact. I cropped and enlarged the golden. The stuck arrow sits at (12.30, 1.40, 12.20), from the dump at tick 90. It points straight away from the eye, so it covers about 3 pixels at the centre of the frame. `Tolerance::default()` allows `max_fraction: 0.001`, about 83 of the frame's 82,944 pixels to differ. The 090 golden would still pass with the stuck arrow missing or turned the wrong way.
  Problem: The test does check that the dump contains "Stuck", but the image can't catch a regression in how a stuck arrow is drawn or oriented.
  Fix: Aim the wall shot obliquely, or move or turn the camera before tick 90, so the stuck shaft shows from the side over a few dozen pixels.

FINDING R1-F4 NON-BLOCKING games/demo/src/lib.rs:1256
  Basis: A comment is now wrong. It says "Nobody in the demo can be hit, so the blade only sweeps", but `ranged::step` now gives the dummy a hit capsule every tick.
  Problem: A swing that passes through the dummy returns hits that are thrown away, and the comment hides that.
  Fix: Update the comment to say swing hits are ignored on purpose, or route them into the bow's `Damages`.

FINDING R1-F5 NON-BLOCKING README.md:266
  Basis: The demo's Makefile targets listed in the README's Development section (the `make -C games/demo foliage-*` lines) don't include the new `make -C games/demo ranged-goldens`. Only the WP's Try it section mentions it.
  Problem: The README doesn't document the new make target.
  Fix: Add a line, `make -C games/demo ranged-goldens   # rebless the four ranged goldens`, next to the foliage targets.

What I checked and found sound:
- **Flight:** the analytic constant-gravity step, drag clamping, the ray and sphere sweep with exclusion of the source, how far along the sweep the hit lands (`ray_cast` normalises its direction, and `shape_cast` scales by length), stuck projectiles not ageing, and lifetime expiry.
- **Ordering:** `step_projectiles` walks the keys of a `BTreeMap` in ascending order, and `Damages::apply` sorts by target, source and then push number, as SPEC says.
- **Saves:** `Projectile` is registered, and adding `oxel_physics::register` to the demo registers nothing twice and adds no new saved components to existing demo entities.
- **Existing dumps:** they don't change, because no existing demo entity has `Health`, `Projectile`, `Bow` or `Dummy`.
- **Docs:** SPEC 5.16 and 5.20 and the README match the code: 12 to 45 m/s over 60 ticks, 25 damage, -Z forward, and no renderer changes.
- **Try it:** the headless command works. The dumps show the arrow stuck at tick 90 and the dummy at health 75 at tick 180. `make -C games/demo ranged-goldens` exists. I didn't run `play`, because it opens a window.
- **Goldens:** I looked at all four. 063 and 162 show an arrow in flight (its feathers and shaft), 090 shows the wall impact (only about 3 pixels, see R1-F3), and 180 shows the dummy after the hit.

Tests I ran:
- `cargo test -p oxel-physics --lib projectile`: 6 passed.
- `cargo test -p oxel-demo --test headless ranged_shots_match_goldens_and_load`: 1 passed, in 128.41 s.

ORCHESTRATOR: The WP file's `## Review` section still holds a stale "Review 1, round 1 … waiting for `make test`" entry from the previous reviewer session, which gave no verdict. It should be replaced by this review.

VERDICT: CHANGES_REQUESTED
### Review 2, round 2 (claude-opus-high for review, 2026-11-12 20:09)
RULING R1-F1 RESOLVED: `games/demo/src/lib.rs:1028-1033` now treats the view as first person only when `BodyView::ShadowOnly` holds, and the lantern block uses the same test (`lib.rs:1063-1074`). `ShadowOnly` always means `fade == 0`, so the bow follows the same rule as the lantern. `ranged::extract` returns before it pushes the bow when `first_person` is false (`ranged.rs:126` and the lines after it). The new regression test `the_bow_viewmodel_follows_camera_mode` draws and releases the bow, switches to third person, holds there for 60 ticks, then switches back and checks the bow returns. I ran `cargo test -p oxel-demo --lib bow` and it passed (1 passed).

FINDING R2-F1 BLOCKING games/demo/tests/headless.rs:58
  Basis: This breaks a project rule in the oxel CLAUDE.md, quoted verbatim: "Golden images render on lavapipe (`AdapterChoice::Software`), compared with tolerance; CI's renders are the reference (`make golden-ci`)." SPEC.md:1210 sets the tolerance: "a pixel differs when any channel differs by more than 8. Shading is continuous, so lavapipe's rounding can move a channel by a step or two; the tolerance absorbs that. A test fails when more than 0.1% of pixels differ (configurable per test)." Only the 0.1% fraction is configurable per test, not the channel threshold. SPEC.md:1329 lists the known risk: "Lavapipe output differs between local Mesa (26.x) and CI Mesa (Ubuntu 24.04)". `.github/workflows/ci.yml:7` runs on `ubuntu-24.04` with its own `mesa-vulkan-drivers`.
  Problem: `ranged-090.png` is now checked with `Tolerance { channel: 0, max_fraction: 0.0 }`, which allows no difference at all. No other golden in the repository does this; `grep 'max_fraction: 0.0'` finds only this line. The golden was rendered on local Mesa 26.2.6. On CI's Mesa, a single channel that rounds one step differently fails `make test`. Re-rendering it from CI with `make golden-ci` would then make it fail locally. This test now depends on two machines rendering identical bytes, which the spec says lavapipe does not guarantee.
  Fix: Keep the channel threshold at 8 and set only `max_fraction: 0.0`, so `Tolerance { channel: 8, max_fraction: 0.0 }`. An arrow that goes missing or is drawn wrongly still changes those pixels by far more than 8. Better still, do R1-F3's original fix and aim the wall shot at an angle, so the default tolerance works.

FINDING R2-F2 NON-BLOCKING crates/oxel-physics/src/projectile.rs:162
  Basis: This is a cost that grows with the size of the world. Every game that fires a projectile pays it every tick, including ticks with nothing in flight.
  Problem: `step_projectiles` collects `sim.keys()`, which is every entity in the simulation, and calls `sim.entity` and `world.get::<&mut Projectile>` on each one, every tick. In the demo it runs every tick from the first draw on, over all village, NPC, prop and door entities, just to find a handful of arrows.
  Fix: Collect keys from `sim.world.query::<(&EntityKey, &Projectile)>()`, sort them, then step in that order. The key-order guarantee stays the same.

What I checked and found sound:
- **R1-F1 fix:** it matches the lantern's rule, and the test also covers the camera switch back to first person.
- **R1-F2, R1-F4, R1-F5 (non-blocking):** these were addressed. The Makefile's default target is `foliage` again, the melee comment is corrected, and README.md:266 lists `ranged-goldens`. The README changes cover only this WP's controls, demo command and make target.
- **Flight and hit code:** I re-read it after review 1's changes. Nothing there changed from what review 1 found sound: the analytic step, how far along the sweep a hit lands, excluding the source through `HitFilter::exclude`, and stuck projectiles not ageing.
- **No pinned dumps change:** `Health` was not dumped before. The demo's `ranged::dump` adds it, but only the dummy has `Health` (`grep Health::new games/demo/src`).
- **Acceptance criteria 1 to 4:** the unit tests cover each one.

Tests I ran:
- `cargo test -p oxel-physics --lib projectile`: 6 passed.
- `cargo test -p oxel-demo --lib bow`: 1 passed.
- I didn't re-run the ranged headless test. Its inputs haven't changed since the builder's round-2 run passed, and R2-F1 is about CI's Mesa, which can't be tested on this machine.

VERDICT: CHANGES_REQUESTED
### Review 3, round 3 (claude-opus-high for review, 2026-11-12 20:17)
RULING R2-F1 RESOLVED: Lines 56-63 of `games/demo/tests/headless.rs` now use `Tolerance { channel: 8, max_fraction: 0.0 }` for tick 90. That keeps SPEC §11's per-channel threshold of 8 and changes only the fraction, which the spec allows per test ("configurable per test"). `Comparison::matches` (`crates/oxel-render/src/image.rs:253`) counts a pixel only when a channel differs by more than `channel`. So rounding differences between Mesa versions of a step or two are absorbed, while a missing or wrongly drawn arrow still fails the test. The comment matches the code. I ran `cargo test -p oxel-demo --test headless ranged_shots_match_goldens_and_load` and it passed (1 passed, 0 failed, 85.21 s) against the unchanged references. That run covers all four goldens and the save replay at ticks 63, 90 and 162.

No new findings. What I checked and found sound:
- **The round-3 change:** this golden tolerance is the only code change since review 2. It touches nothing but the tick-90 comparison.
- **Flight and draw code:** I re-read `crates/oxel-physics/src/projectile.rs:86-242` and found nothing new.
  - On a hit, the fraction along the sweep is taken from the sweep length. Velocity at impact is evaluated at the time of impact, and orientation is computed from it. Stuck and finished projectiles stop stepping.
  - `Draw::speed` gives the minimum when `held` is 0 or 1 and the maximum at `full`. When `full <= 1` it is always full.
  - Everything uses only `sqrt` and arithmetic: no `std` transcendental functions, and no `HashMap`.
- **Physics tests:** `cargo test -p oxel-physics --lib projectile` gave 6 passed, 0 failed.
- **R2-F2:** the `step_projectiles` loop still walks every entity in the simulation each tick. That finding was non-blocking and needs no answer under rule 4, so it stays as a suggestion.

VERDICT: PASS

## Try it

```sh
make build
target/release/oxel-demo headless --adapter software --script games/demo/tests/scripts/ranged.input.ron --shots 63,90,162,180 --dumps 90,180 --out target/ranged
target/release/oxel-demo play
```

Look at the four PNGs: a flying arrow, its partition impact, a second flying arrow and the dummy after impact. The final dump has one `Stuck` projectile and dummy health 75. In play, hold B to draw, aim with the mouse, and release to fire. First use places the dummy in the gallery. Rebuild only these references with `make -C games/demo ranged-goldens`.

## Handoff

Round 3: fixed R2-F1 by restoring the SPEC section 11 channel threshold of 8 for tick 90 while retaining `max_fraction: 0.0`. This absorbs small channel-rounding differences between Mesa versions while allowing no pixel to differ beyond that threshold, so the small end-on arrow remains covered. Updated the test comment accordingly. `cargo test -p oxel-demo --test headless ranged_shots_match_goldens_and_load` passed (1 passed, 0 failed) in 68.77 seconds, covering all four unchanged goldens and mid-flight/stuck save replay. Full `make test` remains deferred to integration. R2-F2 remains a non-blocking performance suggestion; projectile iteration is unchanged.

Round 2: fixed R1-F1 by deriving bow viewmodel visibility from the same `BodyView::ShadowOnly` condition as the lantern. The regression uses the real demo runner: draw/release, switch to third person, remain there for 60 ticks with an empty viewmodel, then return to first person and check the bow reappears after the camera transition. An initial test expected that transition to finish immediately and failed; after waiting for the transition, all 24 demo library tests pass.

Also restored the bare demo Makefile default to `foliage` (confirmed with `make -C games/demo -n`), documented `ranged-goldens` in README, corrected the intentionally ignored melee-hit comment, and removed only the stale 19:53 review entry while retaining the 20:01 review. For R1-F3, retained the existing wall-shot composition and tightened the differing-pixel fraction for tick 90 so it cannot hide the small end-on arrow; round 3 restores the channel-rounding tolerance. The shot still gives a limited view of shaft orientation. All four ranged goldens were inspected again in round 2, and that round's focused rendered golden/save replay test passed in 86.35 seconds against unchanged references. Existing images and pinned dumps were not regenerated. Full `make test` remains assigned to the integration gate.

Implemented `Projectile`, `Payload`, flight/stuck/finished states, impact events, `step_projectiles`, `dump_projectiles`, physics save registration and the `Draw` helper. Flight uses analytic constant-gravity displacement each 60 Hz tick, with one swept ray or sphere per displacement. Default hit processing walks ascending projectile keys; the existing damage queue then orders by target, source and push sequence. Games can call the single-component step and replace the impact response.

Six focused physics tests pass: analytic arc within 1 cm at every tick; ray and sphere crossing a 5 cm wall; source exclusion; ordered simultaneous damage after changing ECS archetype order; stuck and mid-flight save/load replay with exact dumps; draw tap/full/monotonic/cancel/launch-frame behavior; drag and expiration. The save replay test covers retained impact orientation as well as position.

The demo has an opt-in B draw/release action, simple independently authored bow/arrow/dummy models, a scripted partition shot followed by a dummy shot, and four new goldens. I looked at each golden (`ranged-063`, `ranged-090`, `ranged-162`, `ranged-180`): flight, wall impact, flight, dummy outcome. Flying and stuck projectiles use ordinary `Instance` values with position and orientation; no renderer changes are needed. Existing golden files and pinned dumps were not edited. SPEC 5.16/5.20 and README document the APIs and demo controls. No version bump or commit was made, as required for this builder session.

During focused integration, an initial health assertion omitted RON whitespace; it was corrected. The save test then caught missing physics registration in the demo, which now calls `oxel_physics::register`.

WPO verify passed and set status to review. Its reported checks passed: `make lint`, `make build`, `cargo fmt --all --check`, and `cargo clippy --workspace --all-targets --locked -- -D warnings`. The configured `verify_workspace` defers `make test` to workspace verification; no full-suite pass is claimed here. The focused rendered golden and save replay test passed in 94.71 seconds. Existing golden images and pinned dumps have no diff.
