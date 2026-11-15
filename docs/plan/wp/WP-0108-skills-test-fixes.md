---
id: WP-0108
title: Make the crafting and gathering checks regenerable and able to fail
milestone: M4
lane: app
status: todo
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
- [ ] Crafting dumps and gather pins through `OXEL_BLESS`.
- [ ] Exact error positions; scatter rejection fixtures; demo node keys.
- [ ] Relative error paths; gathering error kind; script guard.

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

## Review

## Try it

## Handoff
