---
id: WP-0079
title: Give an NPC's wait retry its own saved field and pin the exact wait limit
milestone: M4
lane: life
status: todo
depends_on: [WP-0077]
builder: code
reviewer: review
owns: [crates/oxel-core/src/npc.rs, crates/oxel-nav/src/npc.rs, crates/oxel-nav/tests/**, crates/oxel-core/tests/**, games/demo/tests/**, SPEC.md, docs/**]
delegate: none
mode: single
skills: []
---

## Goal
An NPC's blocked wait counts only elapsed ticks, and whether she is on her one extra try after a timeout is its own saved field. A test drives the real NPC step with moving blockers and shows she turns back exactly at the configured wait limit.

## Context
- Follows WP-0077 (the NPC wait limit holds when detours keep opening), whose review passed with one non-blocking finding and a follow-up outside its files. Read its merged code and Handoff first. SPEC 5.14 describes the wait, the timeout and the fallbacks.
- **The retry marker shares the wait counter.** WP-0077 couldn't change `crates/oxel-core/src/npc.rs`, so `oxel-nav` encodes "on the extra try" inside `Npc::blocked_ticks` by adding `RETRY = 1 << 62` (`crates/oxel-nav/src/npc.rs:288`, used at about 292 and 449). `blocked_ticks` is saved, so saves and dumps carry that encoding, and its doc (`crates/oxel-core/src/npc.rs:100`, "Consecutive ticks waiting for character clearance") no longer describes it. Add a separate field on `Npc` (for example `retrying: bool`, `#[serde(default)]`) and keep `blocked_ticks` as plain elapsed ticks. A save written before this change has `blocked_ticks` at or above `1 << 62` only while retrying: load it as the new field set, with `blocked_ticks` reduced by the marker, and test that case.
- **R1-F1, the wait limit isn't pinned (`crates/oxel-nav/src/npc.rs:1138`).** `moving_blockers_do_not_extend_the_wait` freezes the walker and calls `steer` directly, skipping the no-progress counting in `step`; with `wait_ticks: 30` it still passes if she turns back at tick 90. Drive the real `advance`/step path with blockers that move and assert the exact tick she turns back (`Fallback::TurnBack`) and that a `Fallback::Wait` resident retries exactly once per timeout as SPEC 5.14 now states.

## Deliverables
- The separate retry field, its doc and `blocked_ticks`' doc; loading of saves that carry the old encoding; the exact-limit test through the real step path; SPEC 5.14 if its wording names the counter.

## Steps
- [ ] Separate field; `oxel-nav` uses it; docs.
- [ ] Old-encoding saves load correctly (test).
- [ ] Exact wait-limit test through the step path.

## Acceptance criteria
1. `Npc::blocked_ticks` only counts elapsed blocked ticks (no marker constant remains), and the retry state is its own `Npc` field with a `///` doc.
2. A save made before this change while an NPC was retrying loads with the same behaviour as before: the tick she turns back or retries is unchanged (test).
3. A test with moving blockers, driven through the NPC step path, shows a `TurnBack` resident turning back at exactly `wait_ticks` blocked ticks and a `Wait` resident retrying once per timeout.
4. Demo NPC positions, the render golden and save continuation are unchanged except for the new field in dumps (named in the Handoff). Same seed and inputs give identical dumps. `make lint` and `make test` pass.

## Verify
```
cargo test -p oxel-nav
cargo test -p oxel-core npc
make lint
make test
```

## Out of scope
- New avoidance behaviour or fallbacks; any game's content.

## Progress log

## Review

## Try it

## Handoff
