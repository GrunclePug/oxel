---
id: WP-0109
title: Rename the water-body ID, validate fishing saves, and draw a steady line
milestone: M4
lane: skills
status: done
depends_on: [WP-0102]
builder: code
reviewer: review
owns: [crates/oxel-core/src/fishing.rs, crates/oxel-core/src/water.rs, crates/oxel-core/src/lib.rs, crates/oxel-core/src/snapshot.rs, crates/oxel-core/tests/fishing*, crates/oxel-render/src/bobber.rs, crates/oxel-render/src/renderer.rs, crates/oxel-render/tests/fishing*, games/demo/src/fishing.rs, games/demo/tests/fishing*, games/demo/tests/golden/fishing-*, SPEC.md, docs/fishing.md]
delegate: none
mode: single
skills: []
---

## Goal
Fishing's public API has unambiguous names, a bad save can't crash it, and the line and bobber look steady on the pixel canvas.

## Context
- Follows WP-0102 (fishing building blocks), whose review passed with these non-blocking findings. A game is about to build on this API, so the rename goes first.
- **R1-F4, name clash (`crates/oxel-core/src/fishing.rs`, around 10):** `oxel_core::fishing::BodyId(u64)` names a water body, while `oxel_asset::BodyId(u32)` already names a skinned body (used by `Skinned::body`). Rename it to `WaterBodyId` everywhere (core, demo, docs, SPEC).
- **R1-F5, panics on a bad save (around 53):** `CatchTable`, `Timing` and `FishingLine` derive `Deserialize` and skip their constructors' checks: a save with `total: 0` panics in `Rng::below(0)`, and one in Reeling with `caught: None` panics at an `expect`. A panic means a bug, never bad input: deserialize through `#[serde(try_from = ...)]` (or equivalent) so a loaded value is re-validated and a bad one fails the load with an error, with tests.
- **R1-F7, steady drawing (`crates/oxel-render/src/bobber.rs`, around 13; SPEC 8):** the line is a 2 mm cuboid, far thinner than a pixel at 384x216, so it rasterizes dotted and will likely flicker as the camera moves. Size it to about a pixel at its distance (or draw it as a line), and interpolate the bobber between the previous and current snapshots like other keyed things, so it doesn't jump once per tick while casting and reeling. Check crawl on a short camera turn with a line out, and update the golden (inspect it).
- **R1-F3, SPEC 5.7:** add `pub bobbers: Vec<Bobber>` to the 5.7 `Snapshot` listing, and say how bobbers are interpolated (after R1-F7).
- **R1-F6, demo dumps (`games/demo/src/fishing.rs`, around 121):** dumps are built from a fresh `Sim::new(101)`, so every header says `tick: 0` while the scenario runs to 29, and the demo's SaveLoad step is a RON round trip of `State` rather than `save::write`/`save::restore`. Set the dump tick from the scenario's tick, and use the real save path in the demo's SaveLoad step.

## Deliverables
- The rename, validated deserialization, a pixel-wide interpolated line and bobber, SPEC 5.7, corrected demo dumps.

## Steps
- [x] Rename to `WaterBodyId`.
- [x] Validated deserialization with failing-save tests.
- [x] Line thickness and bobber interpolation; crawl check; golden.
- [x] SPEC 5.7; demo dump ticks and real save path.

## Acceptance criteria
1. No public `BodyId` remains in `oxel_core::fishing`; `WaterBodyId` is used throughout.
2. Loading a save with an invalid catch table or an inconsistent line state fails with an error, never a panic (tests).
3. The line renders unbroken at native resolution in the golden (inspected), the bobber is interpolated between ticks, and a short camera turn with a line out stays within SPEC 8.6's crawl targets.
4. SPEC 5.7 lists `bobbers`; demo dumps carry the scenario tick and the demo saves through `save::write`/`save::restore`. `make lint` and `make test` pass.

## Verify
```
make lint
make test
```

## Out of scope
- New fishing behaviour.

## Progress log
- 2026-11-15 02:57 [runner] round 1 started for builder code
- 2026-11-15 02:58 [builder gpt-sol-medium] Renamed WaterBodyId and added validated save decoding and real demo save round trip; renderer work underway
- 2026-11-15 02:59 [builder gpt-sol-medium] Core fishing tests pass: 7 passed including invalid saved state rejection; demo dump pins and render evidence next
- 2026-11-15 03:00 [builder gpt-sol-medium] Implemented interpolated pixel-width line; inspected continuous line golden; 25-frame turn crawl 0.4617 percent shimmer 0.0841 percent
- 2026-11-15 03:00 [builder gpt-sol-medium] SPEC snapshot listing and interpolation documented; demo dump ticks corrected and real engine save path tested
- 2026-11-15 03:01 [runner] builder session ran on gpt-sol-medium
- 2026-11-15 03:01 [runner] verification skipped: the builder's wpo verify passed on this tree (only the WP file changed since)
- 2026-11-15 03:01 [runner] independent review: routes of gpt models are left out (the builder's)
- 2026-11-15 03:04 [runner] reviewer session ran on claude-opus-high
- 2026-11-15 03:04 [runner] verified and review passed; done

## Review
### Review 1, round 1 (claude-opus-high for review, 2026-11-15 03:04)
No blocking findings, so WP-0109 passes. I checked all four acceptance criteria and ran the commands in its "Try it" section; they exist and behave as described.

**What I ran and checked:**
- **Core fishing tests:** `cargo test -p oxel-core --test fishing` passes all 7 tests, including `invalid_saved_fishing_state_is_rejected`.
- **Bobber unit test:** `cargo test -p oxel-render --lib bobber` passes 1 test.
- **Demo fishing test:** `cargo test -p oxel-demo --test fishing -- --nocapture` passes and prints `fishing turn: crawl 0.4617%, shimmer 0.0841%`. Those are the numbers in `docs/fishing.md` and the handoff, and they are under the SPEC 8.6 limits of 1.6% and 0.16%.
- **Golden image:** I compared it with the master version. The old line was a dotted trail; the new one is continuous and pale, and the red bobber is visible.
- **Save validation:** I checked it against `FishingLine::tick` and `cast`, phase by phase. Every state the simulation can reach passes, including Reeling's `reel_end - reeling` in [bite, end) with reel_end > elapsed. The bounds also rule out every overflow and underflow: `elapsed + 1`, `bite + window`, `reel_end - elapsed` in `bobber()`, and `below(0)`.
- **Struct names in saves:** saves write struct names, but components and game state still load through `try_from`, and the continuation test proves it.
- **Demo:** SaveLoad now goes through `save::write`/`save::read`/`save::restore`. The dump ticks (3…29) follow `advance`.
- **SPEC 5.7:** it lists `bobbers` and says how they are interpolated.
- **Rename:** no `BodyId` is left in `oxel_core::fishing`.
- **README.md and Cargo.lock:** both unchanged.

FINDING R1-F1 NON-BLOCKING crates/oxel-render/src/bobber.rs:63
  Basis: The WP's Context asks for the line sized "to about a pixel at its distance". Every cube is sized from the endpoint farther from the camera, so the near end is drawn several pixels thick when the camera is close. In first person, with the attachment about 1.1 m away and the bobber about 6 m away, the near end is about 5 px wide. In the golden's camera it is already about 1.8x.
  Problem: The line's thickness depends on the far endpoint's distance, not on each segment's own distance.
  Fix: Work out `pixel` per cube from `camera.pos.distance(point)`, and keep the step at half of that local size.

FINDING R1-F2 NON-BLOCKING games/demo/tests/fishing.rs:75
  Basis: Test strength for AC3. The crawl numbers cover the whole frame (ground, jetty, water), and the line is a few dozen of those pixels, so a line that crawled heavily would hardly move the total. The test does meet AC3's wording.
  Problem: The test doesn't measure the line's own stability.
  Fix: Also run the turn with no bobbers and assert the difference stays small, or count crawl only over the line's pixels.

FINDING R1-F3 NON-BLOCKING crates/oxel-core/src/fishing.rs:131
  Basis: Duplicated rules can drift apart. The checks in `cast` repeat `Timing::validate` (fishing.rs:388-403) term for term, so loading and casting could start accepting different timings after a later edit.
  Problem: The same validation is written twice.
  Fix: Have `cast` call `timing.validate().ok()?` alongside its `origin.is_finite()` check.

FINDING R1-F4 NON-BLOCKING crates/oxel-render/src/bobber.rs:31
  Basis: This is hypothetical; the demo never does it. Bobbers are matched only by character key. If a game cancels a line and recasts in the same tick, the new cast's first frame is blended from the old cast's bobber position.
  Problem: There is no way to mark a new cast as a discontinuity.
  Fix: Skip interpolation when `phase` goes backwards (for example, current is Casting while previous was not), or carry a cast counter in `Bobber`.

FINDING R1-F5 NON-BLOCKING crates/oxel-render/src/bobber.rs:68
  Basis: The Rust guideline says "Avoid `as` casts that can truncate or wrap". This cast is safe because of the clamp just before it, so it is a style point.
  Problem: `(..).clamp(1.0, 16384.0) as u32` and `pixel as f32`.
  Fix: Leave them, or add a short comment noting the clamp bounds the value.

I found nothing wrong with the rename, the demo dump ticks, the SaveLoad path, the doc claims, determinism (all the new code is render-side or plain integer validation), or the instance buffer, which grows to fit.

VERDICT: PASS

## Try it

```sh
cargo test -p oxel-core --test fishing
cargo test -p oxel-demo --test fishing -- --nocapture
```

Expect passing invalid-save and continuation tests, matching scenario dumps,
and the fishing golden with a continuous line. The turn prints crawl and shimmer
percentages and checks the SPEC 8.6 limits.

## Handoff

Renamed the water identity to WaterBodyId. Save decoding validates timings,
weight sums and phase consistency. Demo SaveLoad uses the engine save path;
dump headers now follow the scenario tick. Bobber endpoints interpolate by key;
overlapping pixel-sized line segments cover the line at native resolution.
Inspected the updated lavapipe golden: continuous pale line and visible red bobber.
The 25-frame 0.12-radian camera turn measured 0.4617% crawl and 0.0841% shimmer,
within 1.6% and 0.16% ceilings. SPEC 5.7 documents bobbers and interpolation.
