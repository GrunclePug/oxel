---
id: WP-0080
title: Key shadow faces by their retained ranges and account for the shadow triangle total
milestone: M3
lane: look
status: todo
depends_on: [WP-0024]
builder: code
reviewer: review
owns: [crates/oxel-asset/src/library.rs, crates/oxel-render/src/shadow.rs, crates/oxel-render/src/renderer.rs, crates/oxel-render/tests/**, crates/oxel-tool/src/look.rs, games/demo/tests/**, docs/**]
delegate: none
mode: single
skills: []
---

## Goal
A point light's cached shadow face is redrawn whenever the set of geometry ranges it keeps changes, the displaced-floor contact sheet matches its caption, and the change in the tour's shadow triangle total after WP-0024 merged with master is accounted for.

## Context
- Follows WP-0024 (displaced near geometry), whose review 3 passed with two non-blocking findings, and the review of its merge with master (commit 531afd3), which left one question. Read WP-0024's merged code, Handoff and Review 3 first.
- **R3-F1, stale shadow faces (`crates/oxel-render/src/renderer.rs:1772`, `shadow.rs:861`).** `keep_within` changes which spatial ranges of a caster a face keeps when the light's radius changes, but neither the caster signature nor the light signature includes that membership. If one range stays on a face while another comes into reach, the face can reuse its cached map and miss the new range's shadow. Body slices have the same issue. Include the retained range identities in each face's signature, and test a radius growing across a range boundary.
- **R3-F2, floor sheet caption (`crates/oxel-tool/src/look.rs:321`, `docs/look.md:294`).** The displaced chamber rebuilds floor displacement straight from the height map, bypassing tiles' `displace: 0`, so its floor has 3 cm displacement while the caption says it keeps base geometry. Honour the tile material's displacement setting, or describe the chamber's exception accurately; say which in the Handoff.
- **Merge question, the shadow triangle total.** WP-0024's Handoff recorded 86,983,147 shadow triangles in all over the tour (maxima 29,960 visible, 175,148 shadow); after the merge with master the displacement test reports 86,850,311, with both maxima unchanged. That is 132,836 fewer (0.153%). The merge reviewer ruled out the new per-instance counting (this tour has no streamed foliage and its casters are single-instance) and found no lost or duplicated draw, but nothing explains it. Find the first tick where the per-tick totals differ between WP-0024's parent tree (`d8d0151`) and the merge, and name the change on master that causes it (for example LOD selection, culling or cascade changes in master's 94 commits); if it is a lost draw, fix it.
- **From the review of WP-0024's base-shape navigation fix (bd8bd5d), both non-blocking.** (a) `crates/oxel-asset/src/library.rs` (around 1700): `build_base` rebuilds and triangulates every model at load, then discards the result for models whose level 0 isn't displaced; reuse the first build's displacement flag so only displaced models pay for it. (b) `games/demo/tests/headless.rs:57`: the hostile and ranged dump checks compare a run against its own save continuation, so after re-blessing their goldens they can't show the hostiles still move exactly as on master. Pin the hostiles' positions at a few ticks, like the residents' `recorded_resident_positions`.

## Deliverables
- Face signatures that include retained ranges, with a test; the floor sheet and its caption consistent; a written account of the triangle-total change (and a fix if it reveals a lost draw).

## Steps
- [ ] Reproduce R3-F1 with a radius change across a range boundary; fix the signature.
- [ ] Floor sheet versus caption.
- [ ] Per-tick shadow triangle comparison between d8d0151 and the merged tree; explain or fix.
- [ ] `build_base` only for displaced models; pin the hostile encounter's positions.

## Acceptance criteria
1. A test grows a point light's radius so a second range of a caster comes into reach while the first stays; the face is redrawn and the new range's shadow appears (fails before the fix).
2. The displaced floor contact sheet and `docs/look.md` agree, and the regenerated software sheets byte-match the committed evidence where nothing was meant to change.
3. `build_base` runs only for models with a displaced level 0, and the hostile encounter's positions are pinned at a few ticks (tests).
4. The Handoff names the first differing tick and the cause of the 132,836-triangle difference, with numbers; any lost draw is fixed and tested.
5. Tour goldens and dumps are unchanged unless the fix changes them, each change named. `make lint` and `make test` pass.

## Verify
```
cargo test -p oxel-render
cargo test -p oxel-demo --test displacement
make lint
make test
```

## Out of scope
- New displacement or shadow features; performance work beyond what a fix needs.

## Progress log

## Review

## Try it

## Handoff
