---
id: WP-0081
title: Let the demo leave a three-choice greeting, point cycle errors at the cycle, and keep melee off allies
milestone: M4
lane: life
status: todo
depends_on: [WP-0064, WP-0078]
builder: code
reviewer: review
owns: [crates/oxel-asset/src/story.rs, crates/oxel-asset/tests/**, games/demo/src/ui.rs, games/demo/src/story.rs, games/demo/src/hostiles.rs, games/demo/tests/**, README.md, docs/**]
delegate: none
mode: single
skills: []
---

## Goal
Three loose ends from the story and fight work: the demo can always leave a conversation, a dialogue cycle error names a node that is in the cycle, and a hostile's melee swing never hurts another hostile.

## Context
- Follows WP-0064 (failable quests, located dialogue errors, the story parsed once) and WP-0078 (the demo fight's retreat, detour and cost), whose reviews passed with these non-blocking findings open. Read their merged code and Handoffs first. SPEC's quest and dialogue section and 5.14 hostile behaviour.
- **WP-0064 R1-F3, Leave is hidden (`games/demo/src/ui.rs:52`).** The guide's greeting now has three available responses, but the demo's presentation and input expose only the first two (K and L), so `Leave` can't be chosen until the quest is accepted or refused. Give the player a way to pick every available response (for example a third key, or listing all of them), and update the on-screen labels and README.
- **WP-0064 R1-F4, cycle errors point outside the cycle (`crates/oxel-asset/src/story.rs:618`).** The "cycle without exit" check reports the first node of `stuck`, every node that can't reach an exit, which includes predecessors outside any cycle: for `greeting → loop → spin → loop` it points at `greeting` and calls it part of the cycle. Find an actual cycle among the stuck nodes and locate the error at its first member; name the cycle's nodes in the message.
- **WP-0078 R2-F1, melee hits allies (`games/demo/src/hostiles.rs`).** WP-0078 filtered other `Hostile` entities out of arrow hits only; a hostile's melee swing can still hit another hostile (in the 50-fighter timing test, fighter 0 ended in Flee from an ally's hit). Apply the same ally filter to melee, and keep the recorded fight's pinned transitions (Alert 82, Chase 142, Attack 284, Flee 290, Home 802) unless the filter changes them, saying why.

## Deliverables
- All available responses selectable in the demo, with labels and README; cycle errors located at a cycle member, with a test; melee filtered like arrows, with a test.

## Steps
- [ ] Every available response selectable; labels; README.
- [ ] Cycle error at an actual cycle member; test with a predecessor outside the cycle.
- [ ] Melee ally filter; test; fight pins checked.

## Acceptance criteria
1. In the demo, `Leave` (and any third available response) can be chosen while all three greeting responses are offered; a scripted test chooses it and the conversation closes with the quest still unstarted.
2. A dialogue `greeting → loop → spin → loop` fails the build with the error located at `loop` or `spin` (its line and column) and both named; the existing located-error tests still pass.
3. A hostile's melee swing that reaches another hostile doesn't damage it (test); the recorded fight's transitions and dumps are unchanged or each change is named.
4. Same seed and inputs give identical dumps. `make lint` and `make test` pass.

## Verify
```
cargo test -p oxel-asset
cargo test -p oxel-demo story
cargo test -p oxel-demo hostile
make lint
make test
```

## Out of scope
- New dialogue, quest or combat features; any game's content.

## Progress log

## Review

## Try it

## Handoff
