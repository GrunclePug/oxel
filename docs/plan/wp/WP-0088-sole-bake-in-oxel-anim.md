---
id: WP-0088
title: Bake sole tracks in oxel-anim for any body
milestone: M4
lane: bodies
status: done
depends_on: [WP-0105]
builder: code
reviewer: review
owns: [crates/oxel-anim/**, games/demo/build.rs, games/demo/Cargo.toml, SPEC.md, docs/sole-bake.md]
delegate: none
mode: single
skills: []
---

## Goal
Any game with skinned walkers gets the sole and leg-reach tracks that foot grounding needs from one engine call in its build script, for each of its bodies, instead of copying the demo's code.

## Context
- Follows WP-0057 (leg IK on slopes, turning in place). Its review 2 finding R2-F5 (`games/demo/build.rs`, around line 11): the sole and leg-reach bake (about 80 lines) lives only in the demo's build script and hard-codes the body named "woman", so a game with other rigs (a second body, residents) would have to copy it, and every animation is baked against that one rig.
- **R5-F1 (legacy cleanup) moved to WP-0113** (split on 2026-11-15 23:15, coordinator): this WP no longer retires the legacy grounding types, policy, metric bake or numeric `ground_mode`.
- Move the bake into `oxel-anim`, for example `bake_sole_tracks(&AssetSet, body) -> String` (or per body and clip, whatever WP-0057's data needs), and call it from the demo's build script for each body that walks. Keep the generated output for the demo's woman byte-identical.

**Re-evaluation note (2026-11-15).** Recommend splitting the extraction and the legacy cleanup before another builder round. The ownership block is real: `crates/oxel-core/tests/grounding_policy.rs` imports and tests `GroundingPolicy`, so retiring that runtime type requires moving its tests too. That path is absent from this WP's owns. Open WP-0094 and WP-0095 already own `crates/oxel-core/tests/**`; this evaluator therefore has not added the path or changed their contracts. This is a contract problem, not evidence that the builder needs a higher tier.

The orchestrator should apply this split:

1. **WP-0088: Bake sole tracks in oxel-anim for any body.** Keep the Goal, all four acceptance criteria and the existing Verify block unchanged. Retain the extraction, demo integration, two-body test and original complete-output fingerprint. Own `crates/oxel-anim/**`, `games/demo/build.rs`, `games/demo/Cargo.toml`, `SPEC.md`, `docs/sole-bake.md` and this WP file; release the unrelated cleanup paths. Finish full verification and review of the existing work. Move the R5-F1 cleanup requirement above into the follow-up rather than silently dropping it.
2. **Follow-up: Retire legacy grounding runtime state and preserve older saves.** Depend on WP-0088. Own `crates/oxel-anim/**`, `crates/oxel-core/src/anim_state.rs`, `crates/oxel-core/tests/grounding_policy.rs`, `crates/oxel-physics/src/walker.rs`, `crates/oxel-physics/tests/**`, `games/demo/build.rs`, `games/demo/Cargo.toml`, `games/demo/src/lib.rs`, `games/demo/src/island.rs`, `games/demo/tests/**`, `SPEC.md`, a dedicated cleanup evidence document and its WP file. Move the retired types, policy, metric bake and their tests into the physics test-support reference; remove their runtime/demo/save plumbing; replace numeric `ground_mode` with an enum. Require tests loading older saves (including numeric ground modes and retired fields), identical save/reload continuation, unchanged sole and leg-reach data, and passing `make lint` and `make test`. The obsolete `MOTION` declaration may disappear in this follow-up; do not merely replace WP-0088's original fingerprint to hide changed geometry. Do not change planner algorithms or bounds.

Order the work WP-0088, then cleanup, then WP-0094, then WP-0095, preserving their existing prerequisites. The orchestrator must add the cleanup dependency to WP-0094 and reconcile the overlapping owns before dispatching cleanup; editing those other WPs is outside this evaluator's write contract. No acceptance criterion has been weakened and no cleanup requirement has been removed by this note.

**Split applied (2026-11-15 23:15, coordinator).** The evaluator's split is accepted.
- **This WP:** keeps the reusable bake, the demo integration, the two-body test, the original output fingerprint, its Goal, all four acceptance criteria and Verify. It owns only the bake paths listed in its front matter.
- **Next steps:** finish full verification (`cargo test -p oxel-anim`, `make lint`, `make test`), then go to review.
- **Legacy cleanup:** it is WP-0113, which depends on this WP. WP-0094 now depends on WP-0113.

## Deliverables
- The bake in `oxel-anim` with tests; the demo's build script calling it; SPEC 5.15 / 10 text if they describe where the bake lives.

## Steps
- [x] Move the bake into `oxel-anim`, parameterised by body.
- [x] Demo build script calls it; generated tracks unchanged.
- [x] Test with a second rig size (for example the 1.4 m and 2.1 m bodies WP-0057 tests).

## Acceptance criteria
1. The demo's generated sole and reach tracks are byte-identical before and after.
2. A test bakes two different bodies and gets tracks fitted to each (different leg lengths give different reach).
3. No body name is hard-coded in the engine or the demo's build script beyond the demo's own body list.
4. `make lint` and `make test` pass.

## Verify
```
cargo test -p oxel-anim
make lint
make test
```

## Out of scope
- Changing the grounding planner or its bounds.

## Progress log
- 2026-11-15 23:03 [runner] round 1 started for builder code
- 2026-11-15 23:05 [builder gpt-sol-medium] Extracted parameterised sole bake into oxel-anim and captured unchanged demo output hash; adding regression tests. Legacy policy removal requires changing crates/oxel-core/tests/grounding_policy.rs outside owned paths.
- 2026-11-15 23:06 [builder gpt-sol-medium] Demo uses reusable bake with original byte fingerprint passing; oxel-anim tests pass 20 with 1 ignored and scoped clippy passes.
- 2026-11-15 23:06 [builder gpt-sol-medium] Second body size test passes with reach ratio 1.5. Blocked: extend owns to crates/oxel-core/tests/grounding_policy.rs so legacy GroundingPolicy can move out of core without breaking its existing tests.
- 2026-11-15 23:06 [runner] builder session ran on gpt-sol-medium
- 2026-11-15 23:06 [runner] builder reported blocked; a re-evaluation decides whether the block is real
- 2026-11-15 23:06 [runner] re-evaluating: its builder reported itself blocked
- 2026-11-15 23:12 [runner] evaluator session ran on gpt-sol-xhigh after fallbacks (agy-opus-5.5-high: session_error ())
- 2026-11-15 23:12 [runner] re-evaluation decided split
- 2026-11-15 23:12 [runner] re-evaluation proposes splitting the WP; the orchestrator drafts the new WPs

- 2026-11-15 23:15 [orchestrator] split applied: cleanup moved to WP-0113; owns narrowed to the bake; status changes_requested to finish verification and review
- 2026-11-16 06:55 [runner] round 2 started for builder code
- 2026-11-16 06:55 [builder gpt-sol-medium] Inspected existing extraction, pinned complete-output fingerprint and two-body reach test; scope split removes the earlier cleanup blocker. Full verification next.
- 2026-11-16 06:56 [builder gpt-sol-medium] Animation tests passed; full lint caught single_element_loop in the demo body list. Named the walking body list explicitly; rerunning verification.
- 2026-11-16 06:56 [builder gpt-sol-medium] WPO verify passed and set status to review: animation tests, full make lint, format check and affected-package clippy passed. Fixed the demo body-list lint; original fingerprint and two-body tests remain intact.
- 2026-11-16 06:56 [runner] builder session ran on gpt-sol-medium
- 2026-11-16 06:56 [runner] verification skipped: the builder's wpo verify passed on this tree (only the WP file changed since)
- 2026-11-16 06:56 [runner] independent review: routes of gpt models are left out (the builder's)
- 2026-11-16 06:59 [runner] reviewer session ran on claude-opus-high after fallbacks (agy-opus-5.5-high: session_error ())
- 2026-11-16 06:59 [runner] verified and review passed; done

## Re-evaluation
### After round 1 (gpt-sol-xhigh, 2026-11-15 23:12)
Recorded the split plan in [WP-0088](/home/grunclepug/code/.worktrees/oxel/t3-a575a936-6c3828b6d71d70a2/docs/plan/wp/WP-0088-sole-bake-in-oxel-anim.md:24).

The ownership block is valid. Keep the reusable bake and all four acceptance criteria in WP-0088; move legacy cleanup into a dependent WP before WP-0094 and WP-0095. The note specifies ownership and ordering.

Only the WP note changed. Diff check passed; WPO lint reported 0 errors and 3 existing overlap warnings. Implementation verification remains pending.

DECISION: split

## Review
### Review 1, round 2 (claude-opus-high for review, 2026-11-16 06:59)
No ledger findings to rule on. I checked all four acceptance criteria:

- **AC1 (byte-identical output): met.** I compared `crates/oxel-anim/src/sole.rs` with the removed bake code from `6da999b:games/demo/build.rs`, with `oxel_anim::` mapped to `crate::`. The only differences are rustfmt line wrapping and the skeleton lookup, which now uses `.get(..).ok_or(..)` instead of indexing. Both builds' `target/debug/build/oxel-demo-*/out/soles.rs` are 2,631,231 bytes with SHA-256 `f5bdb519…c5d8`, which matches `docs/sole-bake.md`. The test pins the length and the FNV-1a value.
- **AC2 (two bodies): met.** `sole_bake_fits_each_skeleton` bakes a 1.4 m and a 2.1 m skeleton under separate skeleton IDs and clips, and checks that every leg length scales by 1.5.
- **AC3 (no hard-coded body name): met.** The engine matches clips by skeleton ID. The only name is `"woman"` in the demo's own `WALKING_BODIES` list.
- **AC4 (`make lint`, `make test`): met.** The runner's verify passed. I did not re-run them.
- **Try it: works.** `cargo test -p oxel-anim sole_bake` gave 2 passed, 0 failed, 19 filtered out.
- **Determinism:** no new hash maps, clocks or transcendental functions. This is build-time code moved without change.
- **Spec:** SPEC §5.15 line 460 ("Games bake sole-marker and leg-reach geometry from their clips at build time") is still accurate, and §10 line 1356 (humanoid only) is respected, because a creature body is rejected with "ball_l missing".
- **Docs:** each claim in `docs/sole-bake.md` checks out against the code. The handoff's test count (20 passed, 1 ignored) matches 21 tests in the crate.

FINDING R1-F1 NON-BLOCKING games/demo/build.rs:41
  Basis: The Goal is "for each of its bodies", and `docs/sole-bake.md` says to "put each returned source in its own module". The demo's loop does the opposite: it joins every body's output into one `soles.rs`.
  Problem: If a second name is added to `WALKING_BODIES`, the file declares `pub static MOTION` and `pub static SOLES` twice and the demo stops compiling. The loop looks like it supports several bodies but cannot.
  Fix: Wrap each body's output in `pub mod <name> { … }` in the loop (with its include site updated), or say beside the constant that it holds one body until that is done.

FINDING R1-F2 NON-BLOCKING crates/oxel-anim/src/sole.rs:12
  Basis: The rule in `~/code/rust/CLAUDE.md` says "Libraries define their own error enums with `thiserror`." The crate already has `AnimError`. It is not blocking because the engine's other build-time helpers, `oxel_asset::build::read_assets` and `compile_with_recipes`, already return `Result<_, String>`.
  Problem: This public library function returns `Box<dyn std::error::Error>`, which is not `Send` or `Sync`, and callers cannot match on missing bone versus degenerate leg.
  Fix: Add a `thiserror` enum (missing skeleton, missing bone by name, degenerate leg, with `AnimError` and `fmt::Error` wrapped) and return it.

FINDING R1-F3 NON-BLOCKING crates/oxel-anim/src/sole.rs:3
  Basis: Library docs must say what each public item does. Callers need to know every name the generated source declares in order to place it.
  Problem: The doc comment says the source declares `SOLES`, but it also declares `pub static MOTION`, which is the name that collides in R1-F1.
  Fix: Name both statics in the doc comment.

ORCHESTRATOR: The Deliverables mention SPEC 5.15 / 10 text. Nothing needs changing, but line 460 could optionally name `oxel_anim::bake_sole_tracks` as the engine entry point. This would belong in WP-0113 or a later spec pass.

VERDICT: PASS

## Try it

```sh
cargo test -p oxel-anim sole_bake
```

Both tests should pass: the original demo output fingerprint stays fixed,
and reaches for the 2.1 m rig are 1.5 times those for the 1.4 m rig.

## Handoff

Reusable bake and demo integration implemented. Original output fingerprint
and body-size regression evidence are in `docs/sole-bake.md`.
`cargo test -p oxel-anim`: 20 passed, 1 ignored; doc tests passed (zero tests).
`cargo clippy -p oxel-anim --all-targets --locked -- -D warnings`: passed.

The approved split assigns legacy cleanup to WP-0113; it no longer blocks
this extraction. Legacy types, metric, policy, saves and numeric ground mode
remain for that follow-up. The WPO verification gate records the final
full lint and test results. The initial gate caught a single-element-loop
lint in the demo integration; the walking body list is now a named constant.
