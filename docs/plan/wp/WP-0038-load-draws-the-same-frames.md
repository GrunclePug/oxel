---
id: WP-0038
title: Draw the same frames after a load as in a straight run
milestone: M3
lane: look
status: todo
depends_on: [WP-0026]
builder: code-hard
reviewer: review
owns: [crates/oxel-render/**, crates/oxel-app/**, crates/oxel-core/src/save.rs, games/demo/**, SPEC.md, docs/stability.md]
delegate: none
mode: single
skills: []
---

## Goal
A game saved at any tick and loaded again draws the same screenshots from that tick on as a run that never stopped, as SPEC section 11 already promises, even mid-turn with the stabilizer on.

## Context
- SPEC.md:448, verbatim: "A game can save its whole simulation state at any tick to a file and load it back, continuing bit-identically (matching state dumps and screenshots from that tick onwards)." The dumps do match. The screenshots don't, because render-side state carries over between frames and a loaded run starts it fresh.
- WP-0026's review 1 (read its Review section, the ORCHESTRATOR notes) reproduced this with the anchored canvas. Indoors: tour script, `--save-at 262`, load, shot at tick 300: 25,652 pixels (30.9%) differ. Outdoors with the stabilizer on: yard loads at 194, 230 and 310 differ by 13–26%. `save_and_load_continues_bit_identically` (WP-0028) saves only at tick 300, where the anchor happens to line up again, so it passes.
- WP-0026's review 2 adds a case: the camera stood still from tick 449, yet a yard run saved at tick 521 and loaded differs by 12.9% at tick 525 and 12.7% at tick 600 with the stabilizer on, and is byte-identical with it off. So the anchor stays different for as long as the camera is still, not only while turning. WP-0026's `yard_save_and_load_draws_the_same_sky` runs only with `--stabilize off` because of this: turn it on here.
- The anchor is the known case. Find every piece of render-side state that depends on earlier frames rather than on the snapshot alone, and list them in the Handoff. WP-0026 made the sky depend only on the snapshot (its R1-F1); also check shadow-slot assignment (WP-0018/0019, nearest lights), animation sampling of distant bodies (WP-0008) and any cache keyed on time.
- The approach is yours to choose; say which and why. Three directions:
  - **(a) Save the render state.** Store it in the save as an optional, versioned render section that the runner restores. Simple, but it puts renderer state in a simulation save.
  - **(b) Derive it from the snapshot.** Make each piece a function of the snapshot alone, for example an anchor derived from the camera's history-free state. This changes the stabilizer, so measure crawl before and after (`docs/stability.md`): it must not get worse.
  - **(c) Re-derive at load.** Rebuild the state at load from what the save already holds (the camera and the tick), if that reproduces the straight run's state exactly.
- SPEC.md:448 stays as written. If no approach can meet it, block with the measurements and the options rather than weakening the sentence: changing what a save promises is the owner's decision.
- WP-0022 (rotation crawl) follows this WP and changes the re-anchor rules. Keep the mechanism general enough that WP-0022 can change theta and phi without breaking it.

## Deliverables
- Render-side state that survives a load, the inventory of such state, a SPEC update describing the mechanism, and tests.

## Steps
- [ ] List every frame-to-frame render state and reproduce each mismatch.
- [ ] Implement the chosen approach.
- [ ] Add save/load screenshot tests at awkward ticks, indoors and outdoors.

## Acceptance criteria
1. A headless test saves mid-turn with the stabilizer on (the tour at tick 262, and a yard tick between two sky rebuilds), loads in a fresh runner, and gets screenshots byte-identical to the straight run's from the load tick to at least 60 ticks later.
2. The same test with `--stabilize off` passes too.
3. The Handoff lists every frame-to-frame render state found, with how each is now made load-safe.
4. If the stabilizer changed, `docs/stability.md` shows crawl and shimmer on every SPEC 8.5 path before and after, and none is worse.
5. Dumps unchanged; `make lint` and `make test` pass.

## Verify
```
cargo test -p oxel-render
cargo test -p oxel-app
cargo test -p oxel-demo
```

## Out of scope
- Meeting SPEC 8.6's rotation targets (WP-0022).
- Windowed save paths (`$XDG_DATA_HOME`).

## Progress log

## Review

## Try it

## Handoff
