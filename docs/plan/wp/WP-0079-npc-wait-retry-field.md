---
id: WP-0079
title: Give an NPC's wait retry its own saved field and pin the exact wait limit
milestone: M4
lane: life
status: done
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
- [x] Separate field; `oxel-nav` uses it; docs.
- [x] Old-encoding saves load correctly (test).
- [x] Exact wait-limit test through the step path.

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
- 2026-11-13 11:36 [runner] round 1 started for builder code
- 2026-11-13 11:38 [builder gpt-sol-medium] Read prior handoff and spec; added saved retry field and legacy decoder; measuring real step timing before navigation changes
- 2026-11-13 11:39 [builder gpt-sol-medium] Separated retry state and added legacy load coverage; real step fixture pins turnback at tick 29 and one retry at tick 30 with zero-based ticks
- 2026-11-13 11:39 [builder gpt-sol-medium] Legacy decode and roundtrip tests pass; continuation fixture pins recorded timeout and retry ticks after legacy load
- 2026-11-13 11:39 [builder gpt-sol-medium] Exact real-step timing test passes; documented dump field and Try it; running required verification
- 2026-11-13 11:40 [runner] builder session ran on gpt-sol-medium
- 2026-11-13 11:40 [runner] builder session ended short of review (status in_progress); round not counted; its session is continued
- 2026-11-13 11:40 [runner] round 1 started for builder code
- 2026-11-13 11:40 [builder gpt-sol-medium] Resumed implementation; checked saved diff and timing evidence; running required WPO verification
- 2026-11-13 11:41 [builder gpt-sol-medium] WPO verify passed and set review status; recorded exact gate output in Handoff; ready for independent review
- 2026-11-13 11:41 [runner] builder session ran on gpt-sol-medium
- 2026-11-13 11:41 [runner] verification skipped: the builder's wpo verify passed on this tree (only the WP file changed since)
- 2026-11-13 11:41 [runner] independent review: routes of gpt models are left out (the builder's)
- 2026-11-13 11:42 [runner] reviewer session ran on claude-opus-high
- 2026-11-13 11:42 [runner] verified and review passed; done

## Review
### Review 1, round 1 (claude-opus-high for review, 2026-11-13 11:42)
No ledger entries were open, so there are no rulings.

**What I checked, with nothing found:**
- **Same behaviour as before.** I compared every old use of `RETRY` and `timed_out` with the new code, and each one acts the same:
  - The old start-the-retry check `(wait_ticks..RETRY).contains(&blocked)` is now `blocked >= wait_ticks && !retrying`, which then sets the count to 0 and `retrying` to true. The old code set the count to `RETRY`, which counted the same way.
  - Every place that used to reset the count to 0 (and so dropped the marker) now also clears `retrying`. Those places are `crates/oxel-nav/src/npc.rs:126`, `:152`, `:253` and `:466`.
  - Turning back and the timeout checks in `waiting` and `steer` compare the same elapsed counts as before.
  - Nothing else in `crates/` or `games/` writes `blocked_ticks`; `move_to` goes through `step`.
- **AC1 (separate field):** met. The marker constant is gone, `retrying` has a `///` doc, and the `blocked_ticks` doc is updated. `SavedNpc` repeats all the fields, but the `From` struct literal stops it from drifting without a compile error.
- **AC2 (old saves):** met.
  - `npc_loads_legacy_retry_counter` loads an old save with 2^62+17 as 17 with `retrying` set, and saves and reloads it unchanged.
  - The nav test also loads the old encoding in the middle of the retry, at tick 47. The run that follows matches the run without the reload exactly: retries `[30]`, last detour 56, and count 30 at tick 59.
- **AC3 (exact wait limit):** met. `advance` really calls `step`, and the blockers move every 3 ticks.
  - Each tick adds at most one to the count: once in `waiting`, or once in the progress check, and never both, because `waiting` sets the state to Idle.
  - So turning back at zero-based tick 29 means exactly 30 blocked ticks.
  - The `Wait` resident retries once, at tick 30, and never again through tick 900, which is what SPEC 5.14 says.
- **AC4 (dumps unchanged):** met. No committed fixtures or dumps outside the docs contain `blocked_ticks`, and the Handoff names the new `retrying` dump field.
- **SPEC 5.14:** the changed sentence matches the code.
- **Try it:** `cargo test -p oxel-core npc` passed 2 tests, including `npc_loads_legacy_retry_counter`. `cargo test -p oxel-nav moving_blockers_do_not_extend_the_wait` passed. The WP's 1-based "tick 30 / tick 31" wording matches the test's zero-based 29 and 30.
- **Determinism:** no new hashing, wall-clock time or float transcendentals.

FINDING R1-F1 NON-BLOCKING crates/oxel-nav/src/npc.rs:1182
  Basis: AC3 talks about blocked ticks ("turning back at exactly `wait_ticks` blocked ticks"). The test only pins the tick number. That number implies the count only because the count starts at 0 and goes up by at most one per tick.
  Problem: If a later change made one tick add two to the count, the test could still pass with the tick number unchanged while the count no longer equals `wait_ticks`.
  Fix: When `turned` is first set, also assert `state.0.blocked_ticks == tuning.wait_ticks`.

VERDICT: PASS

## Try it
```sh
cargo test -p oxel-core npc
cargo test -p oxel-nav moving_blockers_do_not_extend_the_wait
```
Both pass: old saves decode elapsed ticks and retry state, and the real step path turns back on blocked tick 30 or starts its only retry on tick 31.

## Handoff
- Added saved `Npc::retrying` (default false); `blocked_ticks` now holds elapsed ticks only. Legacy counters at or above 2^62 decode by subtracting that base and setting retrying. Dumps gain `retrying`; legacy encoded counters become plain elapsed values.
- Navigation clears retry state wherever successful progress or a new activity cleared the old encoded counter. No new fallback behavior.
- Before editing navigation, ran the real-step fixture with zero gait speeds and moving blockers: TurnBack changed destination at zero-based tick 29 with count 30; Wait started its extra try at tick 30 and reached encoded count 2^62+30 at tick 59. The final test pins these values, the final usable detour tick 56, and only one retry through 900 ticks, including loading a legacy retry at tick 47 (elapsed 17).
- Core legacy and roundtrip tests and targeted moving-blocker test passed. Initial test fixture needed `Tick(0)` RON syntax; corrected. WPO verify passed on continuation and set status to review: it reported passes for cargo test -p oxel-nav, cargo test -p oxel-core npc, make lint, cargo fmt --all --check, and workspace Clippy with warnings denied. It selected whole-workspace scope because SPEC.md belongs to no package.
- Existing demo golden, determinism and save-continuation tests remain the rendering and position regression coverage; no render inputs changed.
