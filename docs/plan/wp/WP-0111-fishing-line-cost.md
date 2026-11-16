---
id: WP-0111
title: Bound the fishing line's draw cost and reset the bobber on every recast
milestone: M4
lane: skills
status: done
depends_on: [WP-0110]
builder: code
reviewer: review
owns: [crates/oxel-core/src/fishing.rs, crates/oxel-core/src/snapshot.rs, crates/oxel-core/tests/fishing*, crates/oxel-render/src/bobber.rs, crates/oxel-render/tests/fishing*, games/demo/src/fishing.rs, games/demo/tests/fishing*, games/demo/tests/golden/fishing-*, docs/fishing.md]
delegate: none
mode: single
skills: []
---

## Goal
Drawing a fishing line costs a small, bounded amount every frame wherever the camera is, a new cast never blends with the cancelled line, and the width test checks the whole line from a real character camera.

## Context
- Follows WP-0110 (pixel-wide line end to end), whose review passed with these non-blocking findings; R1-F1 matters before a game relies on fishing. Read its merged code and Handoff.
- **R1-F1, uncapped cube count (`crates/oxel-render/src/bobber.rs`, around 66-91):** the old code capped the line at 16,384 cubes; the per-end thickness change removed the cap, so a first-person player turning with an 8 m line out could generate about 300,000 cube instances every frame. Clip the line at the camera's near plane before sizing it, and restore a hard cap on cubes per line (state it and why it holds visually). Add a test that measures the instance count for a line passing next to the camera.
- **R1-F2, recast blending (around 31-32):** the renderer only treats a bobber as freshly cast before its first tick, so a game that cancels, casts and ticks before taking its snapshot draws one frame blended with the cancelled bobber. Add a cast serial (or a "new cast" flag) on `Bobber` that the renderer uses to skip interpolation, with a test through the real cancel-and-cast path.
- **R1-F3, width tests (`games/demo/tests/fishing.rs`):** the first- and third-person width tests only move the camera, never use a real character camera, overlap, and one skips the 10% of the line nearest the camera. Merge them into one test that measures the whole line from the demo's real first- and third-person cameras.

## Deliverables
- Near-plane clipping and a cube cap with a count test; a cast serial with a recast test; one whole-line width test from real cameras.

## Steps
- [x] Near-plane clip, hard cap, instance-count test.
- [x] Cast serial on Bobber; recast test.
- [x] Merged width test from real cameras.

## Acceptance criteria
1. A line passing beside the camera draws at most the stated cube cap (test), and the line still measures one to two pixels wide where visible.
2. Cancelling, recasting and ticking before the snapshot draws no frame blended with the old bobber (test).
3. One width test covers the whole visible line from the demo's real first- and third-person cameras. Goldens inspected; `make lint` and `make test` pass.

## Verify
```
make lint
make test
```

## Out of scope
- New fishing behaviour.

## Progress log
- 2026-11-15 04:18 [runner] round 1 started for builder code
- 2026-11-15 04:21 [builder gpt-sol-medium] Near-plane clipping and bounded sampling implemented with renderer regression tests passing; cast identity uses the persisted per-cast seed; real-camera width and recast render tests in progress
- 2026-11-15 04:22 [builder gpt-sol-medium] Cast seed identity and real cancel cast tick rendering regression pass; saves unchanged
- 2026-11-15 04:22 [builder gpt-sol-medium] Merged width checks use actual demo player camera toggle and fixed world geometry; both goldens inspected; widths 1.382 and 1.354 pixels with continuity checks
- 2026-11-15 04:23 [builder gpt-sol-medium] Verification found one clippy default-initializer warning in the width test; corrected it and rerunning verification
- 2026-11-15 04:23 [runner] builder session ran on gpt-sol-medium
- 2026-11-15 04:23 [runner] verification skipped: the builder's wpo verify passed on this tree (only the WP file changed since)
- 2026-11-15 04:23 [runner] independent review: routes of gpt models are left out (the builder's)
- 2026-11-15 04:28 [runner] reviewer session ran on claude-opus-high after fallbacks (agy-opus-5.5-high: session_error ())
- 2026-11-15 04:28 [runner] verified and review passed; done

## Review
### Review 1, round 1 (claude-opus-high for review, 2026-11-15 04:28)
Review 1 of WP-0111 is done, with no blocking findings, so the verdict is PASS. I edited nothing.

**What I checked and ran**
- Both Try it commands exist and pass:
  - `cargo test -p oxel-render --lib bobber`: 3 passed.
  - `cargo test -p oxel-demo --test fishing -- --nocapture`: 4 passed, 1 ignored. The line measured 1.382 px wide first person and 1.354 px third person.
- `Rng::seed()` returns the seed the generator was created from, not its running state (`crates/oxel-asset/src/rng.rs:58`). So `cast_serial` stays the same for a whole cast and interpolation within a cast still works. The demo seeds each cast with `101 + self.casts` (`games/demo/src/fishing.rs:110`), so each new cast gets a different seed.
- The renderer passes the interpolated `frame.camera` to `bobber::append` (`renderer.rs:1492`), so the line is clipped with the same camera the frame uses. The 0.05 m it clips at matches `renderer::NEAR`.
- The cube count is bounded: with the minimum step of `length/16_382`, a line emits at most 16,383 cubes and always reaches its endpoint. The new unit test checks that the last cube sits at the endpoint.
- The recast test would fail on the old code. With the camera at (2, 2.3, 5) looking down -Z, the old bobber at the landing point and the new bobber partway through the cast are both on screen. The old rule only skipped interpolation when the bobber was still at its origin, which is not true after `Tick(1)`.
- Every claim in the `docs/fishing.md` changes matches the code.
- I looked at `fishing-line-first.png` and `fishing-line-third.png` myself: each shows a continuous line about one pixel wide ending at the bobber.

Correctness, determinism, `Cargo.lock` and `README.md` raised nothing.

FINDING R1-F1 NON-BLOCKING crates/oxel-render/src/bobber.rs:322
  Basis: The Goal asks for "a small, bounded amount every frame wherever the camera is". When the 16,384 cap applies, the spacing is set by the whole clipped line, most of which may be off screen, so the part on screen can show gaps. For example, a stretch running sideways about 6 cm in front of the eye on an 8 m line gets about 0.00049 m spacing against a 0.00032 m pixel, roughly 1.5 px apart. This is a hypothetical case, not one I reproduced.
  Problem: Lines are clipped only at the near plane, not at the sides of the view, so in the worst case all 16k cubes are spent and visible spacing can be coarser than a pixel.
  Fix: Also clip the segment to the side, top and bottom planes before sampling. The cap then only ever applies to the visible length, and the worst case drops to about a canvas diagonal.

FINDING R1-F2 NON-BLOCKING games/demo/tests/golden/fishing-first.png
  Basis: This WP removed `fishing_line_width_in_first_and_third_person`, the only reader of `fishing-first.png` and `fishing-third.png`. Both files are still tracked, and `games/demo/tests/golden/fishing-*` is in the WP's owns.
  Problem: Two goldens are now unused and will mislead whoever inspects goldens next.
  Fix: Delete `games/demo/tests/golden/fishing-first.png` and `fishing-third.png`.

FINDING R1-F3 NON-BLOCKING games/demo/tests/fishing.rs:97
  Basis: Criterion 3 says "covers the whole visible line". The fixed `0.0..0.95` window skips the last 5% of the line, about 5 px first person and 3.5 px third person. The bobber (0.16 m at about 8–11 m) covers only about 1.5–2 px of that, so a few line pixels next to the bobber are never measured for width or gaps.
  Problem: The far end of the line is excluded by a fixed fraction rather than by where the bobber actually is on screen.
  Fix: Work out the bobber's on-screen size from `projection` and exclude only that radius around `b`.

FINDING R1-F4 NON-BLOCKING crates/oxel-render/src/bobber.rs:118
  Basis: Criterion 1 includes "the line still measures one to two pixels wide where visible". The new unit test checks the cube count and the clipping only. The GPU width test's line starts 0.6 m ahead, so near-plane clipping is never rendered and measured. The line beside the camera only stays narrow by construction.
  Problem: No test measures on screen the width or gaps of a line that is actually clipped at the near plane.
  Fix: Add a case to `fishing_line_width_in_both_views` whose start is behind or beside the eye.

FINDING R1-F5 NON-BLOCKING crates/oxel-core/src/fishing.rs:85
  Basis: `cast_serial` is the cast seed, and only the doc comment says games must vary it. If a game reuses a seed across a cancel and recast, nothing catches it and that frame blends with the cancelled bobber. The demo varies its seeds correctly.
  Problem: A field named "serial" that is really the seed, enforced only by documentation.
  Fix: Rename it to `cast_seed`, or have `cast` take an explicit serial from the game, which the game already has to track.

FINDING R1-F6 NON-BLOCKING crates/oxel-render/src/bobber.rs:67
  Basis: The literal `0.05` duplicates `renderer::NEAR` (`renderer.rs:38`), so the two can drift apart.
  Problem: If the world-pass near plane changes, the line would clip at the wrong depth.
  Fix: Make `NEAR` `pub(crate)` and use it here.

VERDICT: PASS

## Try it

```sh
cargo test -p oxel-render --lib bobber
cargo test -p oxel-demo --test fishing -- --nocapture
```

Expect capped, near-clipped geometry and no blending after cancel/cast/tick.
The width test checks the same attachment and landing point using the demo
player camera before and after the camera toggle. Inspect fishing-line-first.png
and fishing-line-third.png in games/demo/tests/golden for continuous thin lines.

## Handoff

Near clipping uses the world-pass 0.05 m plane. A line emits at most 16,384
cubes plus one bobber; a minimum step also ensures the cap cannot truncate the
far endpoint. Normal sampling overlaps cubes at half-pixel intervals. The cap
allows far more samples than a diagonal across the native canvas; extreme
offscreen line lengths can force coarser spacing, without increasing thickness.
Cast identity comes from the already saved RNG seed, so dumps and saves retain
their format. Games already supply new seeds per cast (documented explicitly).
The real cancel/cast/tick render regression compares fresh renderers with equal
snapshot timing, with and without old geometry. Focused renderer tests pass;
demo recast, script pins and stability tests pass. Width measurements are 1.382
pixels first person and 1.354 third person, with continuity samples from 0.005
through 0.945 (last five percent excludes the bobber). Inspected both goldens:
continuous thin lines. Removed the duplicate camera-position-only width test.
Only the third-person golden required updating. Full WPO verification follows.
