---
id: WP-0062
title: Build foliage columns off the render thread and check the impostor band
milestone: M3
lane: world
status: todo
depends_on: [WP-0041]
builder: code-hard
reviewer: review
owns: [crates/oxel-render/**, crates/oxel-terrain/**, games/demo/**, SPEC.md, docs/performance.md, docs/stability.md, docs/look.md]
delegate: none
mode: single
skills: []
---

## Goal
Walking through generated land with foliage never hitches when the eye crosses into a new column, distant trees are shown to fade into impostors without pops, and foliage texels match the props around them closely enough to read as one world.

## Context
- Follows WP-0041 (foliage), whose review 1 deferred three non-blocking findings here. SPEC 5.19 and 7 (foliage), SPEC 4 (texel density), SPEC 8.6 (rotation targets), `docs/performance.md` (foliage measurement).
- **Columns off the render thread** (WP-0041 R1-F2). Foliage columns are built inside `Renderer::render`: each runs `World::foliage` over 1,344 candidates with a `sites_in` and a `patch` call. The first frame builds 225 columns and each 64 m crossing builds 15, an upper bound of about 2.6 ms a column, so a windowed walk can stall for tens of milliseconds at a crossing. Build them on the existing `TerrainWorkers`, and have headless runs wait for them the way terrain patches already do, so goldens and dumps stay identical. `TerrainChunk::build` (`crates/oxel-terrain/src/stream.rs`) computes the same placements a second time and nothing reads them: share one computation or drop the unused copy.
- **Impostor band** (R1-F5). The 220 m "impostor" golden puts the eye inside another stand, so it doesn't show impostors; nothing moves the eye through the 144-192 m band where mid meshes fade into impostors; the switch between the eight impostor views is an instant swap at a 45 degree sector boundary (`crates/oxel-render/src/foliage.rs`). Pick a viewpoint with a clear view of distant trees, add a moving-eye and a strafe check across the band with a pop or crawl bound, and crossfade (or dither between) adjacent impostor views if the check shows the swap.
- **Texel density** (R1-F7). Leaf materials use 4 texels per metre and bark 8 against SPEC 4's default of 16, so near leaves read as 25 cm blocks. Try 16 (or the highest density the budget allows) and compare shots; keep the change only if the look improves and the timing guards hold, and say which in the Handoff.
- **Timing.** WP-0041's guards stay: foliage adds at most 15 ms to the island tour, and the gallery holds 40 ms. Timings are only valid on a quiet machine: run them serially and report the load average next to each number; if the machine is loaded, say so and stop timing.

## Deliverables
- Foliage columns built on the terrain workers; one placement computation.
- A clear impostor golden, a moving-eye and strafe check across the band, and a crossfade between views if needed.
- The texel density decision with shots and timings.
- `docs/performance.md`, `docs/look.md` and SPEC updates where behaviour changes.

## Steps
- [ ] Move column building to the workers; headless waits; drop the duplicate placements.
- [ ] Impostor golden viewpoint, band and strafe checks; crossfade if needed.
- [ ] Texel density trial and decision.
- [ ] Quiet timing run; docs.

## Acceptance criteria
1. The render thread builds no foliage column: a windowed or headless frame that crosses a column boundary does no placement work on the render thread (a test or counter shows it), and headless goldens and dumps are unchanged by the move.
2. A moving-eye run through 144-192 m and a strafe across an impostor sector boundary stay within a stated pop or crawl bound (tested), and the impostor golden shows distant trees with a clear line of sight; every changed golden is named in the Handoff and was inspected.
3. The texel density decision is recorded with before and after shots.
4. On a quiet machine the foliage overhead stays at most 15 ms and the gallery at most 40 ms; SPEC 8.6 targets hold on the forest report.
5. `make lint` and `make test` pass.

## Verify
```
make lint
make test
make -C games/demo foliage-tour
make -C games/demo foliage-report
```

## Out of scope
- The island tour's own 40 ms (WP-0061), water (WP-0042), weather (WP-0043).

## Progress log

## Review

## Try it

## Handoff
