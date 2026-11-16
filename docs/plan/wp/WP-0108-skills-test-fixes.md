---
id: WP-0108
title: Make the crafting and gathering checks regenerable and able to fail
milestone: M4
lane: app
status: done
depends_on: [WP-0101]
builder: code
reviewer: review
owns: [crates/oxel-asset/src/gather.rs, crates/oxel-asset/src/craft.rs, crates/oxel-asset/tests/gather*, crates/oxel-asset/tests/craft*, crates/oxel-core/src/gather.rs, crates/oxel-core/src/items.rs, crates/oxel-core/tests/gather*, crates/oxel-terrain/src/scatter.rs, crates/oxel-terrain/tests/scatter*, games/demo/src/crafting.rs, games/demo/src/gather.rs, games/demo/tests/crafting*, games/demo/tests/gather*, games/demo/tests/pinned/**, games/demo/assets/gather/**, Makefile, docs/crafting.md, docs/gathering.md]
delegate: none
mode: single
skills: []
---

## Goal
The crafting and gathering tests regenerate with `make golden` like the other demo fixtures, every check can fail when the behaviour it guards breaks, and their error messages read correctly.

## Context
- Follows WP-0100 (crafting) and WP-0101 (resource nodes), whose reviews passed with these non-blocking findings. Tests and messages only; no behaviour change is expected (if a fix exposes a bug, fix it and say so).
- **Crafting dumps:** `crafting-4/8/9/10.dump` hold output from before WP-0101's timed-`Craft` fix, the test rewrites their tick line before comparing, and `make golden` can't regenerate them. Regenerate them for the current code, compare exactly, and bless them through `OXEL_BLESS` / `make golden`.
- **Gather pins:** only a hand-run `#[ignore]` recorder rewrites them; make them bless through `OXEL_BLESS` like the other tests.
- **Asset error positions:** the gather (and recipe) error test only checks line and column are above 0, so a fallback to 1:1 passes; assert the exact line and column.
- **Scatter filters:** the scatter test never shows a candidate rejected, so removing the water or slope check might not fail it; add fixtures where each filter must reject a candidate.
- **Demo node keys:** the demo herb node's key says cell `z=1` while both demo nodes sit in cell (256, 0), and neither is placed by `scatter`; make the keys match their cells (or place them with `scatter`).
- **Error paths and kinds:** gather and recipe asset errors show absolute paths unlike other asset kinds; make them relative like the rest. Harvest failures return `ItemError::InvalidRecipe`, which reads as a recipe error; give gathering its own error (variant or message).
- **Crafting script guard:** in `games/demo/src/crafting.rs` (around 621) a waited `Craft` advances `sim.tick` without ticking an in-progress `Start` craft; reject a script that runs `Craft` while a `Start` craft is active, with a clear error naming the step and a test.

## Deliverables
- Regenerable fixtures, failing-capable checks, correct error paths and kinds, the script guard.

## Steps
- [x] Crafting dumps and gather pins through `OXEL_BLESS`.
- [x] Exact error positions; scatter rejection fixtures; demo node keys.
- [x] Relative error paths; gathering error kind; script guard.

## Acceptance criteria
1. `make golden` regenerates the crafting dumps and gather pins; the tests compare them exactly with no rewriting.
2. Each tightened check fails against a deliberately broken variant (named in the Handoff): exact error positions, each scatter filter, the script guard.
3. Gather and recipe errors show paths relative like other asset kinds; harvest failures no longer read as recipe errors.
4. Other fixtures, goldens and dumps unchanged. `make lint` and `make test` pass.

## Verify
```
make lint
make test
```

## Out of scope
- New crafting or gathering behaviour.

## Progress log
- 2026-11-15 01:23 [runner] round 1 started for builder code
- 2026-11-15 01:26 [builder gpt-sol-medium] Added exact fixture comparisons with OXEL_BLESS support, corrected demo node cells, relative diagnostics, gathering errors and active craft script guard; focused builds underway
- 2026-11-15 01:27 [builder gpt-sol-medium] Exact location tests and both scatter filter mutations fail as intended; corrected node cells and fixture regeneration verified
- 2026-11-15 01:27 [builder gpt-sol-medium] Relative diagnostics, InvalidGather and step-numbered Craft guard implemented; all five broken variants fail and focused tests pass; running final verification
- 2026-11-15 01:27 [runner] builder session ran on gpt-sol-medium
- 2026-11-15 01:27 [runner] builder session ended short of review (status in_progress); round not counted; its session is continued
- 2026-11-15 01:27 [runner] round 1 started for builder code
- 2026-11-15 01:28 [builder gpt-sol-medium] Resumed checkout and inspected implementation and existing mutation evidence; running required verification gate
- 2026-11-15 01:28 [runner] builder session ran on gpt-sol-medium
- 2026-11-15 01:28 [runner] verification skipped: the builder's wpo verify passed on this tree (only the WP file changed since)
- 2026-11-15 01:28 [runner] independent review: routes of gpt models are left out (the builder's)
- 2026-11-15 01:33 [runner] reviewer session ran on claude-opus-high
- 2026-11-15 01:33 [runner] verified and review passed; done

## Review
### Review 1, round 1 (claude-opus-high for review, 2026-11-15 01:33)
WP-0108 passes review: I found no blocking problems, only two minor ones. I didn't change anything in the checkout. `git status` shows only the WP's own files changed.

**What I ran and checked**
- **Try it commands:** both `cargo test` lines in the WP run and pass. The crafting suite passed 2 tests, the demo gather suite 1, asset gather 2, core gather 4 and terrain scatter 1.
- **Water filter (criterion 2):** I broke the filter in a scratch copy. The old check at `scatter.rs:41` caught it first, so I removed that check too, and the new sea-corner check at `scatter.rs:70` then failed on its own. So it really guards the filter: the sea cell does yield candidates once the water check is gone.
- **Slope filter (criterion 2):** with the slope check removed, and the old check at line 42 removed too, the new check `steep.len() < dry.len()` fails.
- **Script guard:** my scratch run of this mutation failed because the temp directory filled up, so this rests on reading the code. If the guard always passes, `Start` has already taken the tokens, so `Craft` records an error and `run` returns `Ok`. The test's `unwrap_err()` then fails.
- **Recipe error positions:** these were already asserted exactly (`craft.rs:283`, `invalid_recipes_locate_each_field`), as the Handoff says. The gather positions are now asserted exactly too.
- **Fixtures (criteria 1 and 4):** both tests now read the dump files at runtime, write them when `OXEL_BLESS` is set, and compare them exactly. `make golden` runs `OXEL_BLESS=1 cargo test --workspace --all-targets`, so it covers them. Only the 7 named dumps changed. The herb node's new key `z=0` matches its position (2050, 2) on the 8 m grid.
- **Error kind:** every failure in `ResourceNode::tick` now returns `InvalidGather`, and `InvalidRecipe` is only used in `crafting.rs`.

No open findings to rule on; the ledger was empty.

FINDING R1-F1 NON-BLOCKING crates/oxel-asset/src/build.rs:76
  Basis: Criterion 3 asks for paths "relative like other asset kinds". Other kinds' build errors go through `prefix` (`build.rs:63-68`) and read `assets/material/x.ron: …`. Recipe and gather errors from `craft::load` and `gather::load` skip `prefix` (lines 76 and 87) and read `recipe/x.ron:…`. They are relative now, just without the `assets/` part. The fix is in `build.rs`, which this WP doesn't own, so it can't block.
  Problem: a bad recipe or gather file fails the build with a path one level shorter than every other asset kind's.
  Fix: add `.map_err(prefix)` to the `craft::load` and `gather::load` calls in `build.rs`.

FINDING R1-F2 NON-BLOCKING crates/oxel-asset/src/gather.rs:95
  Basis: consistency of messages; the WP's goal is that "their error messages read correctly".
  Problem: when the recipe directory can't be read, the error now says `recipe: {e}`. The same failure for the gather directory still gives only `e.to_string()`, with no path at all.
  Fix: use `format!("gather: {e}")` there.

ORCHESTRATOR: R1-F1's fix needs `crates/oxel-asset/src/build.rs`, which isn't in WP-0108's owned files. Add it to this WP or to a follow-up if build errors should match exactly.

VERDICT: PASS

## Try it

```sh
cargo test -p oxel-demo --test crafting --test gather
cargo test -p oxel-asset --test gather -p oxel-core --test gather -p oxel-terrain --test scatter
make golden
```
Tests should pass; golden regenerates the crafting and gathering dumps along with
the other workspace fixtures. The active-Start script test checks a step-3 error.

## Handoff

- Craft pins now compare exact current output: operations 4/8/9/10 have ticks
  8/10/12/12. Gather pins change only the herb key from z=1 to z=0; both kinds
  occupy cell (256, 0). Other fixtures remain unchanged.
- All eight pins were deliberately replaced with stale text, then regenerated
  using OXEL_BLESS on the two ordinary integration tests (the same tests run by
  make golden). Regenerated bytes matched the expected current fixtures exactly.
- Focused checks passed: demo crafting 2, demo gathering 1, asset gathering 2,
  core gathering 4, terrain scatter 1. An initial asset test failed due to wrong
  expected columns; corrected constants passed.
- Mutation evidence: each deliberately broken variant exited 101 with a failing
  test: gather location lookup replaced by offset 0; recipe location lookup
  replaced by offset 0; scatter water rejection removed; scatter slope rejection
  removed; Craft active-work guard replaced by true. All mutations restored.
  Recipe positions were already exact before this WP and also reject the mutation.
- Asset loader diagnostics now use paths relative to the asset root. Invalid
  gathering yield tuning/resolution uses InvalidGather. Craft while Start work
  is active rejects the script with a one-based step number, before waiting.
