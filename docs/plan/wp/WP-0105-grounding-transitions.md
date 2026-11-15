---
id: WP-0105
title: Ground residents and hostiles, smooth walk start, and guard the correction peak
milestone: M4
lane: bodies
status: todo
depends_on: [WP-0057]
builder: code
reviewer: review
owns: [games/demo/src/npc.rs, games/demo/src/hostiles.rs, crates/oxel-nav/src/npc.rs, crates/oxel-physics/src/walker.rs, crates/oxel-physics/tests/**, games/demo/tests/**, games/demo/Makefile, SPEC.md, docs/**]
delegate: none
mode: single
skills: []
---

## Goal
Residents and hostiles are grounded like the player, a walker's grounding correction doesn't pop at walk start or restart at any body size, every transition path applies the same reference correction, and a numeric guard catches a regression of the walk-start peak.

## Context
- Follows WP-0057 (conventional grounding: per-foot probes, two-bone IK, eased pelvis, swing blend-out, an eight-tick transition blend). Its review 5 passed with these non-blocking findings in `crates/oxel-physics/src/walker.rs`. Read its merged code, Handoff and SPEC 5.15.
- **First: ground residents and hostiles (MR-F1 from WP-0057's merge review, deferred here, decided with Sol).** Their snapshots hard-code `ground: None` (`games/demo/src/npc.rs` around 318, `games/demo/src/hostiles.rs` around 256), and neither movement path calls the grounding probes, so their feet float or sink on slopes, while SPEC 5.15 says every walker gets per-foot support probes. Compute conventional contacts after their movement and animation updates, persist them with each character (saved), and publish them through `Skinned.ground`. Remove SPEC 5.15's temporary note that NPC grounding lands with WP-0105. Tests: a resident and a hostile on a slope keep planted soles within 3 cm, and a save mid-walk continues identically, for both paths. Demo resident pins, hostile pins and goldens change only where NPCs stand on slopes; name and inspect each.
- **Walk-start peak (review 5 note).** With no numeric per-tick correction bound left, the recorded walk-start correction maximum is 72 mm at 2.1 m, close to the original 86 mm pop R1-F1 reported; only inspection guards it. Add a numeric guard: assert the per-tick correction change at walk start and restart stays at or below its recorded maximum plus a small stated margin at 1.4, 1.8 and 2.1 m, so a regression fails a test. Reduce the peak if R5-F2's fix allows, and record the new numbers.
- **R5-F2 (around 342-396):** add 2.1 m walk-start and restart windows to `grounding-playback`, and either ease the contact weight within the transition or say in SPEC 5.15 that the contact weight and the reach floor are not part of the eight-tick blend.
- **R5-F3 (around 362-370):** apply the same `reference` correction in the transition re-probe as in `probe_ground`, through one shared helper.
- **R5-F4 (around 280-291):** apply the crossfade and turn-preparation reserve only while terrain correction is active (support that isn't flat).
- Flat-ground snapshots, dumps and goldens stay byte-identical; any changed golden is named and inspected.

## Deliverables
- The three fixes, the numeric walk-start guard, the playback windows, SPEC 5.15 wording if needed.

## Steps
- [ ] Shared reference-correction helper (R5-F3); reserve only on non-flat support (R5-F4).
- [ ] Walk-start and restart easing or SPEC wording (R5-F2); 2.1 m playback windows.
- [ ] Numeric walk-start/restart guard at all three sizes.

## Acceptance criteria
0. Residents and hostiles are grounded: on a slope their planted soles stay within 3 cm, and a save mid-walk continues identically, for both paths (tests).
1. A test fails if the walk-start or restart correction change exceeds its recorded maximum plus the stated margin, at 1.4, 1.8 and 2.1 m.
2. The transition re-probe and `probe_ground` share one reference-correction helper (a test exercises both paths with the same input).
3. Flat ground pays no turn or crossfade reserve (test); flat dumps and goldens are byte-identical.
4. `make lint` and `make test` pass; changed goldens named and inspected.

## Verify
```
cargo test -p oxel-physics
make lint
make test
```

## Out of scope
- The exact planner (WP-0106); stairs (WP-0082); jumping (WP-0058).

## Progress log

## Review

## Try it

## Handoff
