---
id: WP-0063
title: Let a closed door seal its doorway's light and air
milestone: M4
lane: life
status: done
depends_on: [WP-0067]
builder: code
reviewer: review
owns: [crates/oxel-core/src/interior.rs, crates/oxel-core/src/door.rs, crates/oxel-core/tests/**, games/demo/src/village.rs, games/demo/src/lib.rs, games/demo/tests/**, SPEC.md, docs/**]
delegate: none
mode: single
skills: []
---

## Goal
Standing outside a closed door, a character sees the outdoors unchanged; standing inside a closed room, she sees the room unchanged. The blend between indoor and outdoor light and air across a doorway follows how far its door is open, so it grows as the door swings open and shrinks as it closes, and never jumps.

## Context
- SPEC 5.22 (doors and interiors). `InteriorSpace::weight` (`crates/oxel-core/src/interior.rs`) eases from 0 at `blend` outside a doorway's threshold through 0.5 on it to 1 at `blend` inside, whatever the state of a door in that doorway. So with a closed door, a point 1 m outside already gets weight 0.38 (blend 2 m), and the room's ambient, fog and lamp scale reach through a shut door. A game found this on its first enterable house (reported 2026-11-12).
- **The fix.** Let a `Doorway` know its door: an optional door entity key, or a way for `Indoors::at` to look up the `Door` whose leaf spans the doorway. Its openness (the eased `open`, 0 to 1) scales the doorway's band: closed, the doorway behaves like wall (base value on each side); fully open, today's band unchanged; in between, a continuous mix. Choose how (scale the band's influence by openness, or blend between the walled and open weights) and say why. A doorway with no door (an open arch, the demo hall's stair exit) keeps today's behaviour exactly.
- **Continuity.** The weight at a fixed point must change smoothly as the door swings (no step larger than the door's own per-tick change allows), and smoothly as she walks through an open doorway, as today.
- **Saves and dumps.** Nothing new to save if the weight is derived from the saved `Door`; check and say so. Dumps keep `Indoors` as today.

## Deliverables
- Door-aware doorway weights in `oxel-core`, the demo's cottage wired to it, tests, SPEC 5.22.

## Steps
- [x] Link doorways to their doors; scale the band by openness.
- [x] Wire the demo cottage; check the village goldens.
- [x] Tests; SPEC 5.22.

## Acceptance criteria
1. Unit tests: with the door closed, the weight is 0 at every point outside the box and 1 at every point inside, across the doorway band; fully open, it equals today's weight at every sampled point; a doorless doorway is unchanged.
2. At a fixed point in the band, the weight changes monotonically and smoothly as the door opens over its swing (a test bounds the per-tick step).
3. The demo village's door-and-interior run still renders without a visible jump across the threshold (the existing frame-to-frame check passes). Any changed village golden is named in the Handoff with why, and was inspected (the closed-door frames from outside should now show no indoor tint).
4. `make lint` and `make test` pass.

## Verify
```
cargo test -p oxel-core
cargo test -p oxel-demo
make lint
make test
make build
```

## Out of scope
- Sound through doors, windows as openings, any game's content.

## Progress log
- 2026-11-12 23:17 [runner] round 1 started for builder code
- 2026-11-12 23:19 [builder gpt-sol-medium] Linked doorways to saved door keys and eased openness; cottage wired and baseline continuity tests added; next verify rendered village and saves
- 2026-11-12 23:20 [builder gpt-sol-medium] Core continuity test passed; SPEC and linked save fixture updated; waiting for village render build before final verification
- 2026-11-12 23:28 [builder gpt-sol-medium] Village render, goldens, determinism and save continuation passed; inspected captures 15 145 200; largest threshold step 3.12449 below 4; no changed goldens
- 2026-11-12 23:40 [builder gpt-sol-medium] Verify passed and set review; core and demo tests, lint, release build, format and workspace Clippy passed; verifier did not report make test, noted in Handoff
- 2026-11-12 23:41 [runner] builder session ran on gpt-sol-medium
- 2026-11-12 23:41 [runner] verification skipped: the builder's wpo verify passed on this tree (only the WP file changed since)
- 2026-11-12 23:41 [runner] independent review: routes of gpt models are left out (the builder's)
- 2026-11-13 00:14 [runner] reviewer session ran on claude-opus-high
- 2026-11-13 00:14 [runner] verified and review passed; done

## Review
### Review 1, round 1 (claude-opus-high for review, 2026-11-13 00:14)
The review of WP-0063 passes with four minor findings, none blocking. I also ran the one required check the builder hadn't: `make test` passed with exit 0 (all 67 test groups ok, no failures). That covers criterion 4.

What I checked:
- **The weight change:** a closed door now behaves like wall, so the weight is exactly 0 outside the box and 1 inside. Fully open gives the old band unchanged, and a doorway with no door keeps the old behaviour.
- **Saves:** door links keep the same key through a save, and loading a mid-swing save continues identically.
- **The real village run:** I dumped the player's indoor state from the release build. With the player at the closed door (tick 129) the weight is 0.0; the old formula would have given about 0.24 there. As the door opens it rises smoothly: about 0.0008, 0.018, 0.063, 0.121 and 0.179 at ticks 131, 135, 140, 145 and 150.
- **The demo's halls:** they have no doors, so leaving them unlinked is correct.
- **The Try it command:** `make run` passes `ARGS` to `oxel-demo`, and every flag it uses exists. It works.
- **Determinism and ordering:** the new code adds no hash maps, clock reads or float library calls, and doors are visited in a fixed order.

FINDING R1-F1 NON-BLOCKING SPEC.md:524
  Basis: the spec is the approved design, and section 5.22 now disagrees with itself and the code.
  Problem: the new paragraph sits above the section's opening sentence ("Doors open and close a doorway…") and is written as design rationale. The Interiors bullet (SPEC.md:531) still lists `Doorway`'s fields without the door link, and still says `Indoors::at` finds the greatest `InteriorSpace::weight`, which is now only the fully open case. The Tests and Demo bullets don't mention the linked cottage door or the new test.
  Fix: fold the door link into the Interiors bullet (fields, and how `Indoors::at` scales by openness), and mention the linked cottage door and the closed-door test in the Demo and Tests bullets.

FINDING R1-F2 NON-BLOCKING crates/oxel-core/src/interior.rs:157
  Basis: a stale doc comment on a public field misleads callers.
  Problem: `Indoors::weight` is documented as "([`InteriorSpace::weight`])", but `Indoors::at` now fills it from the door-aware weight, which differs from `InteriorSpace::weight` whenever a linked door is not fully open.
  Fix: say it is the door-aware weight from `Indoors::at`.

FINDING R1-F3 NON-BLOCKING games/demo/tests/headless.rs:248
  Basis: test gap. The visible result this WP fixes (no indoor tint outside a closed door) has no rendered or dumped check.
  Problem: none of the village goldens shows the closed door from close by. Tick 15 is far from the door, and 145 is mid-swing. The dumps are at 200 and 480. The fix is covered only by the unit test. My dump shows weight 0.0 at tick 129, but nothing pins it.
  Fix: add a dump at 129 to the village test and assert `"Indoors": (interior: None, weight: 0.0)`.

FINDING R1-F4 NON-BLOCKING crates/oxel-core/src/interior.rs:139
  Basis: the existing "first doorway's band counts" rule interacts with closed doors.
  Problem: if a room's first doorway has a closed door and its band overlaps an open second doorway, the function returns at the first one. The open doorway's band is then ignored and the weight steps at its edge. No current room has overlapping doorways.
  Fix: skip doorways that are fully closed and keep searching, or document the limitation.

ORCHESTRATOR: `Doorway` gets a new public field, `door`, so other crates that build a `Doorway` struct literal need `door: None` added. barrow is one of them. This is a breaking API change for the version bump. Saves made before this change load with the cottage's door unlinked, so it keeps the old open-arch behaviour.

VERDICT: PASS

## Try it

```sh
make run ARGS="headless --adapter software --script games/demo/tests/scripts/village.input.ron --shots 15,145,200,420,470 --out target/closed-doors"
```

Inspect the PNGs in `target/closed-doors`: outdoors at the closed door, its opening swing, the warm interior, and the smooth return outdoors.

## Handoff

Doorway influence is multiplied by smoothstep-eased `Door.open`, blending between the box and the original open band. This keeps fixed-point changes bounded by eased door movement. Optional saved entity keys connect doors to openings; no new animation state is saved. Missing links seal the opening, and absent links preserve arches. The geometric `InteriorSpace::weight` query still assumes fully open doors; runtime `Indoors::at` resolves the links. `Indoors` dump fields are unchanged. The core save/load fixture now uses a linked door.

Pinned original band samples are 0, 0.15625, 0.5, 0.84375, 1 at longitudinal offsets -1, -0.5, 0, 0.5, 1 with blend 1. Unit coverage checks closed box values, the original fully open values, doorless values, monotonic per-tick opening bounded by eased openness, and missing linked entities.

The focused village headless test passed, including two-process determinism, all six existing golden comparisons and half-open save/load continuation. No golden changed. Largest threshold frame step: 3.124490620177469 at tick 426 (limit 4.0). Inspected independent software captures at ticks 15, 145 and 200: exterior in daylight without indoor tint, partly open leaf, and warm interior. Captures are under `target/closed-doors` (generated, uncommitted).

WPO verify passed and set status to review. Reported checks: core tests, demo tests, make lint, make build, formatting check and workspace Clippy. Although `make test` is listed above, the verifier did not report running it; no standalone full-workspace test result is claimed.
