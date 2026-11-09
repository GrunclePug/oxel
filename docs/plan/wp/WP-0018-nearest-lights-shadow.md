---
id: WP-0018
title: Give shadow slots to the nearest lights
milestone: M2
lane: m2
status: done
depends_on: [WP-0017]
builder: code
reviewer: review
owns: [crates/oxel-render/**, games/demo/tests/**, docs/demo.png, SPEC.md]
delegate: none
mode: single
skills: []
---

## Goal
When more shadowed lights are in a frame than there are shadow slots (`MAX_SHADOWS`, 4), the slots go to the lights nearest the camera, without shadows popping on and off as the player moves, so a carried light never costs a nearby torch its shadow.

## Context
- Today `crates/oxel-render/src/renderer.rs` (the light loop, about line 747) gives the slots to the first four shadowed lights in snapshot order (`light.shadows && shadow_lights.len() < MAX_SHADOWS`). Found in barrow: the carried lantern is spawned before the chamber's four torches, so it takes a slot and the fourth torch, beside the player, lights without shadows while torches far away keep theirs.
- Pick by distance from the eye to the light's snapped position (ties by key, so the order is deterministic). To avoid popping, keep render-side state across frames the way `light_state` keeps snapped positions: a light holding a slot keeps it until another shadowed light is nearer by a margin (pick it, e.g. 1 m, and say why). Shadow-map caching (signatures per slot, `crates/oxel-render/src/shadow.rs`) must keep working: a light that keeps its slot is not redrawn; a slot handed to another light is.
- Rendering never feeds back into the simulation; this is render state only. A headless run renders each frame from its snapshot in order, so the choice is deterministic across runs.
- Document the rule in SPEC 7.5 (which today says only "up to four lights").
- Goldens: where a frame has more than four shadowed lights, shadows may move to nearer lights. Rewrite and look at any that change; the demo's tour and render tests may have none.

## Deliverables
- Nearest-first shadow slots with hysteresis; render tests; SPEC 7.5.

## Steps
- [x] Rank shadowed lights by distance with a hold margin; keep caching per slot.
- [x] Render tests; goldens; SPEC.

## Acceptance criteria
1. A render test with six shadowed lights gives the four nearest the camera their shadows (checked on the shadow-slot assignment and on a golden), whatever their order in the snapshot.
2. A test moving the camera slowly between two lights at nearly equal distance shows a slot changes hands at most once per crossing of the margin (no flicker frame to frame).
3. A light that keeps its slot is not redrawn (cache hits as before); `make crawl-tour` still meets SPEC 8.6 and its numbers are in the Handoff.
4. `make lint` and `make test` pass.

## Verify
```
cargo test -p oxel-render
cargo test -p oxel-demo
```

## Out of scope
- More than four slots, soft shadows, per-light priorities set by the game.

## Progress log
- 2026-11-08 23:24 [runner] round 1 started for builder code
- 2026-11-08 23:32 [builder claude-opus-low] Nearest-first shadow slots with 1 m hold, tests, golden, SPEC 7.5 done; crawl-tour holds; next verify
- 2026-11-08 23:32 [builder claude-opus-low] tests goldens spec done
- 2026-11-08 23:34 [runner] builder session ran on claude-opus-low
- 2026-11-08 23:34 [runner] verification skipped: the builder's wpo verify passed on this tree (only the WP file changed since)
- 2026-11-08 23:39 [runner] reviewer session ran on claude-opus-high
- 2026-11-08 23:39 [runner] verified and review passed; done

## Review
### Review 1, round 1 (claude-opus-high for review, 2026-11-08 23:39)
All four acceptance criteria hold. The one finding below is non-blocking.

**What I checked and ran**
- **Lint and tests:** `make lint` is clean and `make test` passes across the whole workspace, golden comparisons included.
- **New tests:** `cargo test -p oxel-render --test shadows` passes 5 of 5, including the two new tests. `cargo test -p oxel-render --lib shadow` passes 2 of 2 unit tests.
- **Criterion 1:** the test checks the slot assignment on four snapshot orders and checks the golden. The renders of the other three orders must match the first exactly. Under the old first-four rule, the reversed order would give the slots to lights 102–105, so the test tells the two rules apart. I looked at `shadow-nearest.png`: it shows the corridor with posts as described.
- **Criterion 2:** in the 5 cm walk, B takes over only once B is more than 1 m nearer (x just past 0.5). The ±0.4 m sway would flicker every frame without the hold margin and gives no handover with it, so the test really exercises the hold.
- **Criterion 3 (caching):** the signature still includes the light's key and snapped position. A slot handed to another light therefore redraws, and a kept slot hits the cache, as the walk test asserts on every frame. An empty slot keeps its old signature and is never sampled. If the same light comes back unchanged, the cache hit is valid, because the signature also covers casters.
- **Criterion 3 (`make crawl-tour`):** I'm not allowed to run it, so I couldn't confirm the Handoff's numbers myself.
- **Shader:** `world.wgsl:204` indexes layers as `slot * 6 + face` from `color.w`, so slot indices with gaps (for example, only slot 3 in use) work. The first-person view still turns shadows off for all its lights.
- **Other uses of `shadow_lights`** (`renderer.rs:876`, `:949`, `:994`, `:1165`) all handle `None` correctly. A key that appears twice is guarded at `renderer.rs:768`.
- **Determinism:** the new state is render-only and kept in a fixed-size array. Sorting uses `total_cmp` with the key as tie-break, and no hash maps are involved.
- **Docs:** each Handoff and SPEC claim matches the code. That covers ties going to the lower key, holders keeping their slot index, newcomers taking the lowest free slot, and empty slots being skipped. One exception is the qualifier in R1-F1 below.
- **Try it:** `cargo test -p oxel-render --test shadows` exists and runs the tests that produce the golden.
- **Scope:** every changed path is inside the WP's owns. `README.md` and `Cargo.lock` are untouched.

FINDING R1-F1 NON-BLOCKING SPEC.md:475
  Basis: the new SPEC bullet says slots go to the nearest shadowed lights "whatever their order in the snapshot". The code only considers the first `MAX_LIGHTS` (8) lights in snapshot order (`renderer.rs:747`, `.take(MAX_LIGHTS)`). The Handoff says so, but the SPEC doesn't. Nothing in the demo has more than 8 lights, so this is not a reproduced defect.
  Problem: in a scene with 9 or more lights, a shadowed torch right beside the player but past index 8 gets neither light nor shadow, while farther lights earlier in the snapshot keep both. The same snapshot-order problem the WP fixes for shadows remains for lighting itself.
  Fix: add "among the first eight lights" to the SPEC bullet. Alternatively, a later WP could rank all lights by distance before applying the 8-light cap.

VERDICT: PASS

## Try it
```
cargo test -p oxel-render --test shadows
```
Look at `crates/oxel-render/tests/golden/shadow-nearest.png`: six lights down a corridor, each beside a post; the four nearest posts cast shadows, the two farthest do not, whatever the lights' order in the snapshot.

## Handoff
- `oxel_render::shadow::assign_shadow_slots` ranks shadowed lights (among the first `MAX_LIGHTS`) by distance from the eye to the snapped light, ties by key. A holder counts as `SHADOW_HOLD` = 1 m nearer, and keeps its slot index; newcomers fill free slots lowest first. 1 m is far above the 1/16 m grid snap and a carried light's bob, and well below torch spacing in a room. The renderer keeps last frame's slots (`shadow_slots`, render state only) and reports them in `FrameInfo::shadow_slots`. `ShadowMaps::render` now takes `&[Option<ShadowLight>]` indexed by slot, so per-slot signatures keep caching; an empty slot is skipped.
- Tests: unit tests in `shadow.rs` (nearest four in any order, ties by key, margin and kept indices). `tests/shadows.rs`: `the_four_nearest_lights_cast_shadows_whatever_the_order` (assignment plus new golden `shadow-nearest`, four snapshot orders render identically; the old first-four rule fails it for the reversed order) and `a_slot_changes_hands_once_per_crossing` (5 cm steps from A to B: exactly one handover, at x in (0.5, 0.6); 60 frames swaying at plus/minus 0.4 m: none; on every frame `shadow_redraws` equals the number of slots that changed hands, so kept slots hit the cache). Existing cache tests pass unchanged.
- Goldens: `make golden` changed nothing but adding `shadow-nearest.png`; the demo has no frame with more than four shadowed lights in reach. `docs/demo.png` unchanged.
- `make crawl-tour` (SPEC 8.6): anchored 7.2339% crawl, 0.4606% shimmer, 70 rebases; naive 8.2278%, 0.4847%. Anchored no worse than naive, shimmer under 0.75%.
- SPEC 7.5 gains a bullet stating the rule and the margin.
- `make lint` clean.
