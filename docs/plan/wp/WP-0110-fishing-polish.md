---
id: WP-0110
title: Keep the fishing line a pixel wide end to end, and tidy the fishing checks
milestone: M4
lane: skills
status: todo
depends_on: [WP-0109]
builder: code
reviewer: review
owns: [crates/oxel-core/src/fishing.rs, crates/oxel-core/tests/fishing*, crates/oxel-render/src/bobber.rs, crates/oxel-render/src/renderer.rs, crates/oxel-render/tests/fishing*, games/demo/src/fishing.rs, games/demo/tests/fishing*, games/demo/tests/golden/fishing-*, docs/fishing.md]
delegate: none
mode: single
skills: []
---

## Goal
The fishing line is about one pixel wide along its whole length, in first and third person, and the fishing checks measure what they claim.

## Context
- Follows WP-0109, whose review passed with these non-blocking findings. Read its merged code and Handoff.
- **R1-F1, line too thick near the camera (`crates/oxel-render/src/bobber.rs`):** the thickness is set from the bobber end's distance, so the end near the camera is drawn too thick: about 5 px in first person where it should be about 1. Size the thickness per end (or per segment) from each end's own distance, so it stays about a pixel wide end to end; check first and third person.
- **R1-F2, crawl measured over the whole frame:** the demo's turn test measures crawl and shimmer over the whole frame, so a crawling line barely moves the number. Measure them over the line's own screen region as well (or mask to it) and hold that to SPEC 8.6's targets.
- **R1-F3, duplicate validation:** `cast` repeats the checks `Timing::validate` already does; call `Timing::validate` instead so they can't drift apart.
- **R1-F4, recast in the same tick:** cancelling and recasting in one tick blends one frame from the old bobber position; reset the bobber's interpolation on a new cast (a new line key or a teleported flag), with a test.
- **R1-F5:** replace the two `as` casts with checked conversions (or `#[expect]` with the reason).

## Deliverables
- Per-end line thickness, a region crawl check, shared timing validation, the recast reset, checked casts.

## Steps
- [ ] Per-end thickness; first- and third-person goldens inspected.
- [ ] Line-region crawl and shimmer check.
- [ ] `Timing::validate` in `cast`; recast reset with a test; checked casts.

## Acceptance criteria
1. The line is within about one to two pixels wide along its length in first and third person (a test measures it in the rendered golden), goldens inspected.
2. Crawl and shimmer over the line's screen region stay within SPEC 8.6's targets on the demo's camera turn.
3. `cast` uses `Timing::validate`; a cancel and recast in one tick draws no blended frame (test); no unchecked `as` casts remain in the fishing code.
4. `make lint` and `make test` pass.

## Verify
```
make lint
make test
```

## Out of scope
- New fishing behaviour.

## Progress log

## Review

## Try it

## Handoff
