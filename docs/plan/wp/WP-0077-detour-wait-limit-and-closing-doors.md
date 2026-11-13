---
id: WP-0077
title: Keep the NPC wait limit with detours and ease a door's last closing tick
milestone: M4
lane: life
status: todo
depends_on: [WP-0074]
builder: code
reviewer: review
owns: [crates/oxel-nav/src/npc.rs, crates/oxel-nav/tests/**, crates/oxel-core/src/interior.rs, crates/oxel-core/tests/**, games/demo/tests/**, SPEC.md, docs/**]
delegate: none
mode: single
skills: []
---

## Goal
A resident blocked on her way still gives up (or keeps waiting) exactly as SPEC 5.14 says, even when detours keep opening and closing around her, and the indoor weight across overlapping doorways eases smoothly as a door finishes closing.

## Context
- Follows WP-0074 (closed-door interiors, overlapping doorways, detours after a timeout), whose review passed with three non-blocking findings. Read its merged code and Handoff first. SPEC 5.14 (scheduled NPCs, avoidance and the wait) and 5.22 (doors and interiors).
- **R1-F1, the wait limit can be dodged (`crates/oxel-nav/src/npc.rs:384`).** WP-0074 resets the wait counter to 0 on every new detour. If blockers keep moving, the count can bounce between 0 and 1 forever, so a resident set to turn back never does, which breaks SPEC 5.14's wait limit. Reset only once the wait has already run out, so a detour found after the timeout gets a fresh try but detours found while waiting don't extend the wait.
- **R1-F2, endless retries (`npc.rs:403`).** A resident set to keep waiting now retries the same unreachable detour after every timeout, forever; SPEC 5.14 still says she keeps waiting, and no test covers either behaviour. R1-F1's fix should cover this; state the resulting behaviour in SPEC 5.14 and test it.
- **R1-F3, a step as a door closes (`crates/oxel-core/src/interior.rs:140`).** With overlapping doorways, WP-0074 skips a doorway once its door is fully closed, so the indoor weight jumps on the tick a closing door reaches fully closed instead of changing smoothly. Make the closed doorway's contribution fade out continuously with the door's eased openness (as the single-doorway mix already does) rather than dropping out at the end. The reviewer also noted that WP-0074's two new SPEC sentences sit in the wrong paragraphs; move them to where they belong (5.14 avoidance, 5.22 Interiors).

## Deliverables
- The wait-limit fix and the closing-door fix, with tests; SPEC 5.14 and 5.22 wording.

## Steps
- [ ] Wait counter resets only after the wait has run out; tests with blockers that keep moving.
- [ ] Keep-waiting residents: stated behaviour, tested.
- [ ] Overlapping doorways ease through the last closing tick; test.
- [ ] SPEC sentences in the right paragraphs.

## Acceptance criteria
1. A test with blockers that move every few ticks, opening and closing detours, shows a resident set to turn back doing so within the wait limit, and one set to keep waiting not retrying the same unreachable detour forever (the behaviour SPEC 5.14 now states).
2. WP-0074's detour-after-timeout test still passes, as do the existing avoidance tests, demo NPC positions, render golden and save continuation.
3. A test closing a door whose doorway overlaps an open one shows no per-tick weight step larger than the eased openness step, including the tick the door reaches fully closed.
4. Same seed and inputs give identical dumps across two runs. `make lint` and `make test` pass.

## Verify
```
cargo test -p oxel-nav
cargo test -p oxel-core interior
make lint
make test
```

## Out of scope
- New avoidance or door features; any game's content.

## Progress log

## Review

## Try it

## Handoff
