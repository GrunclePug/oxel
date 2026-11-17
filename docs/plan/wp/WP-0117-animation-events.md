---
id: WP-0117
title: Add validated animation events and record the creature strike
milestone: M4
lane: creatures
status: done
depends_on: [WP-0094]
builder: code-hard
reviewer: review
owns: [crates/oxel-asset/src/anim.rs, crates/oxel-asset/src/build.rs, crates/oxel-asset/src/format.rs, crates/oxel-asset/tests/**, crates/oxel-tool/src/anims.rs, crates/oxel-tool/src/preview.rs, crates/oxel-anim/src/tests.rs, crates/oxel-render/src/renderer.rs, games/demo/assets/anim/yard_wolf_lunge.ron, SPEC.md, README.md, docs/**]
delegate: none
mode: single
skills: []
---

## Goal
Animation clips can carry named, validated events at exact ticks, exposed as immutable asset data, and the creature lunge records exactly one `strike` event, so gameplay can time a damage window from clip data and never from posed bones.

## Context
- Split from WP-0095 on 2026-11-16, following its evaluator's split. WP-0095 (creature combat) consumes this.
- **Decided with Sol, 2026-11-14:** WP-0093 records the lunge's strike tick only in a RON comment and `oxel_tool::anims::CREATURE_STRIKE_TICK`. `AnimData` (`crates/oxel-asset/src/anim.rs`) has no field for it.
- **The format:** add optional named events, `events: [(tick, "strike")]`.
  - **Validation at build:** the tick lies within the clip and names are unique per tick. Define and test how events behave at the endpoints and across a loop.
  - **Access:** expose events on `AnimData` and through the generated typed IDs.
  - **Generation:** `oxel anims` writes them for the lunge, with exactly one `strike` event on a combat lunge.
  - **Docs:** document the format in SPEC 9.6 (and SPEC 10 if it lists the format).
- **Compatibility:** omit the field when it's empty, so every existing clip, dump and golden stays byte-identical. Test it.
- **Constructors to update:** the deserialized `Anim` in `crates/oxel-asset/src/format.rs` (around 183), whose schema rejects unknown fields, and the direct `AnimData` constructors in:
  - `crates/oxel-tool/src/preview.rs` (around 662);
  - `crates/oxel-anim/src/tests.rs`;
  - `crates/oxel-render/src/renderer.rs` (around 3046).
- **Renderer authorization (coordinator, 2026-11-16):** `crates/oxel-render/src/renderer.rs` is granted to this WP only to give the existing synthetic test clip an empty event list. No other renderer change. WP-0061 (the island budget, which owns the renderer) now runs after WP-0095 and therefore after this WP.
- SPEC wording is decided with Sol under the owner's standing instruction.

## Deliverables
- Optional animation events with build validation, typed access and docs; the lunge's `strike` event; constructors updated; compatibility tests.

## Steps
- [x] Add `events` to the animation format and `AnimData`, with build validation, endpoint and loop semantics, and generated typed access.
- [x] Update every `AnimData` constructor, including the renderer's synthetic clip (empty list only).
- [x] Have `oxel anims` write the lunge's single `strike` event, and regenerate `yard_wolf_lunge.ron`.
- [x] Test validation failures, endpoint and loop behaviour, and byte compatibility of existing clips, dumps and goldens. Document the format in SPEC 9.6, README and docs, then run format, lint and workspace tests.

## Acceptance criteria
1. A clip with events builds when valid. Out-of-range ticks, duplicate names on a tick and other invalid events fail the build with a clear message (tests).
2. Events are reachable from `AnimData` and the generated typed IDs, and endpoint and loop semantics are documented and tested.
3. The regenerated lunge clip has exactly one `strike` event at the recorded strike tick. Every other clip, dump and golden is byte-identical.
4. The only renderer change is the synthetic clip's empty event list. `make lint` and `make test` pass.

## Verify
```
make lint
make test
```

## Out of scope
- Driving gameplay from the event (WP-0095); any other renderer change.

## Progress log
- 2026-11-16 19:53 [runner] round 1 started for builder code-hard
- 2026-11-16 19:55 [builder gpt-sol-high] Added event format, validation, immutable queries and generated event constants; updated synthetic constructors; recorded 205 pre-change byte baselines; next regenerate lunge and test
- 2026-11-16 19:56 [builder gpt-sol-high] Updated all direct constructors; renderer diff is only an empty events list; documented validation, endpoint and loop semantics and generated access
- 2026-11-16 19:57 [builder gpt-sol-high] make anims regenerated only the lunge event line; 92 asset unit tests and four event tests pass including 205 fixed byte baselines; generator test run is compiling
- 2026-11-16 19:57 [builder gpt-sol-high] Documented format and timing semantics, added validation and compatibility regressions, and completed Try it and Handoff; running required workspace verification
- 2026-11-16 19:58 [builder gpt-sol-high] All nine generator tests passed, including repeatability, committed outputs and strike event count; WPO workspace verification is running
- 2026-11-16 20:08 [builder gpt-sol-high] Explicit make test has passed demo unit tests, animation checks, pinned dumps and render goldens so far; existing bounded stair correction integration test is still running with no reported failure
- 2026-11-16 20:33 [builder gpt-sol-high] Explicit make test passed all workspace targets and doctests with zero failures; existing ignored tests remained ignored; next build binaries and finalize gate
- 2026-11-16 20:34 [builder gpt-sol-high] All acceptance checks complete: make test passed workspace targets and doctests; make build passed in 51.90 seconds; focused tests and byte baselines pass; rerunning final verification
- 2026-11-16 20:35 [runner] builder session ran on gpt-sol-high
- 2026-11-16 20:35 [runner] verification skipped: the builder's wpo verify passed on this tree (only the WP file changed since)
- 2026-11-16 20:35 [runner] independent review: routes of gpt models are left out (the builder's)
- 2026-11-16 20:38 [runner] reviewer session ran on claude-opus-high
- 2026-11-16 20:38 [runner] verified and review passed; done

## Review
### Review 1, round 1 (claude-opus-high for review, 2026-11-16 20:38)
RULING: no findings were open in the ledger.

FINDING R1-F1 NON-BLOCKING crates/oxel-asset/tests/animation_events.rs:78
  Basis: This is a maintenance risk, not a reproduced defect, so it doesn't block. The project rule (CLAUDE.md) says "Golden images render on lavapipe (`AdapterChoice::Software`), compared with tolerance; CI's renders are the reference (`make golden-ci`)". The Makefile backs it up: `make golden` runs `OXEL_BLESS=1 cargo test --workspace --all-targets` (Makefile:50), and `make golden-ci` copies CI's `actual.png` files over the committed goldens (Makefile:53-58).
  Problem: `pre_event_clip_dump_and_golden_bytes_stay_fixed` permanently pins the exact length and FNV-1a hash of 205 committed files. That covers every render golden, every demo dump and every clip, and the test lives in the unrelated `oxel-asset` crate. The baseline was written by hand and no make target regenerates it. After this merges, any legitimate golden or dump refresh will fail `make test` in `oxel-asset`, and so will any later regeneration of a clip. That includes the documented `make golden` and `make golden-ci` flows and WP-0061, which is queued next and owns the renderer. Fixing it then means hand-computing hashes. The WP's "stays byte-identical. Test it" is about this change, and other checks already guard it:
  * `git status` shows only `yard_wolf_lunge.ron` changed among assets, dumps and goldens.
  * `the_command_writes_the_demo_cycles_byte_for_byte` and `creature_command_is_repeatable_and_committed` compare clips to the committed outputs.
  * The existing golden and dump tests still run.
  Fix: Narrow the permanent test to what this WP can break: the clip files, or better, only the parse and generation output for clips without events. Keep `docs/animation-events-baseline.txt` as one-time evidence. Or drop the test and cite the existing committed-output and golden tests.

FINDING R1-F2 NON-BLOCKING crates/oxel-asset/tests/animation_events.rs:24
  Basis: This is a test gap. AC1 asks for "a clear message", and part of that message is where the error is.
  Problem: Every event problem is reported at the first `events:` needle (anim.rs:98, `("events:".into(), 0, …)`). The tests only use a one-line file, so the assertion `anim/test.ron:1:` would pass whatever line the error pointed to. Nothing shows that a multi-line clip like the lunge points at line 8.
  Fix: Add one multi-line invalid case that asserts the `events:` line number.

FINDING R1-F3 NON-BLOCKING crates/oxel-asset/src/build.rs:351
  Basis: This is a minor efficiency point.
  Problem: `generate` parses every anim's RON a second time after `validate_with` has already parsed and checked it. The demo's 136 KB idle and its other clips get parsed twice on every game build. It's correct as written: the parser is the same (`ron::from_str`), so the result can't diverge.
  Fix: Optional. Take the events from the validated result, or leave it as it is.

Where I found nothing:
* **Validation:** the range is `0..=length` for clips that play once and `0..length` for loops, blank names are rejected, duplicates per tick use an ordered map, and negative or fractional ticks fail to parse. All of it matches SPEC 9.6.
* **`events_at`:**
  * Loops take `checked_rem`, so a zero length is safe.
  * A clip that plays once fires its endpoint once.
  * This matches `oxel_anim::clip_time` (`rem_euclid` for loops, `clamp(0, length)` otherwise).
* **Determinism:** no `HashMap` and no floats.
* **Constructors:** the renderer diff is exactly one `events: Vec::new()` line (AC4). The preview and anim test constructors are updated the same way.
* **Generated code:** `target/*/build/oxel-demo/*/out/assets.rs` contains `pub mod events { pub const YARD_WOLF_LUNGE: &[(u32, &str)] = &[(18, "strike")]; }`. Clips without events emit no module, and the generator test checks that.
* **AC3:** the regenerated lunge has exactly one `events: [(18, "strike")]` line. `git status` shows no other clip, dump or golden changed.
* **Docs:** SPEC 9.6 and SPEC 10 (line 1374), the README and `docs/creatures.md` match the code. The README change only covers this WP's feature.
* **Commands I ran:**
  * `cargo test -p oxel-asset --test animation_events`: 4 passed.
  * `cargo test -p oxel-tool anims::tests`: 9 passed.
* **Try it:**
  * `rg -n 'events:' games/demo/assets/anim` prints only `yard_wolf_lunge.ron:8: events: [(18, "strike")],`.
  * `make anims` exists at Makefile:131. I didn't run it because it rewrites the asset tree. The committed-output tests above cover its result.

ORCHESTRATOR: R1-F1 should be settled before WP-0061 or any golden refresh lands. If the pinned-hash test stays, every later golden, dump or clip change must also hand-edit `docs/animation-events-baseline.txt`, and the documented `make golden` and `make golden-ci` flows will fail `make test`.

VERDICT: PASS

## Try it

```sh
make anims
rg -n 'events:' games/demo/assets/anim
cargo test -p oxel-asset --test animation_events
```

Expect exactly one event field, in `yard_wolf_lunge.ron`: `events: [(18, "strike")]`.
All four focused tests should pass. Other clips, dumps and goldens retain their
recorded bytes; the lunge differs only by that line.

## Handoff

Implemented optional event pairs with build diagnostics for out-of-range ticks,
duplicate names per tick and blank names. Non-looping endpoints fire once;
loops use a half-open tick range with tick zero at each wrap. `AnimData.events`
and stateless `events_at(u64)` expose the data; generated typed clip IDs have
matching constants in `anim::events`. No event module is emitted for empty clips.

Regenerated clips through `make anims`; only the lunge gained an event line.
Recorded 205 pre-change clip, dump and golden lengths/FNV-1a fingerprints in
`docs/animation-events-baseline.txt` and pinned them with an integration test.
Renderer change is exactly one empty event list in its existing synthetic clip.
Updated SPEC 9.6/10, README and creature/event documentation. No version bump.

Focused asset verification: 92 unit tests and four event integration tests passed.
The initial compatibility test ran before regeneration completed and failed on
the missing lunge event line; rerunning after regeneration passed.
All nine focused generator tests passed, including committed-byte output and
single-strike checks. WPO verify passed (rustfmt fixer, make lint, format check,
workspace Clippy) and set status to review. Its output did not list make test,
so that target was run explicitly: all workspace targets and doctests passed
with zero failures; existing ignored tests remained ignored.
`make build` also passed (`cargo build --release --locked`, 51.90 s).
