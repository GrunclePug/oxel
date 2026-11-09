---
id: WP-0019
title: Light the eight nearest lights
milestone: M2
lane: m2
status: done
depends_on: [WP-0018]
builder: code
reviewer: review
owns: [crates/oxel-render/**, games/demo/tests/**, docs/demo.png, SPEC.md]
delegate: none
mode: single
skills: []
---

## Goal
A frame with more lights than the renderer draws (`MAX_LIGHTS`, 8) lights the ones that matter most to the view, nearest first, without lights popping on and off as the player moves, so a scene with many torches never drops the one beside the player.

## Context
- `crates/oxel-render/src/renderer.rs` (the light loop, about line 747) takes `frame.lights.iter().take(MAX_LIGHTS)`: the first eight in snapshot order. A ninth light beside the player gets neither light nor shadow while farther lights earlier in the snapshot keep both (WP-0018 review, R1-F1). WP-0018 then assigns the four shadow slots by distance among those eight (`oxel_render::shadow::assign_shadow_slots`, `SHADOW_HOLD` 1 m, render state kept across frames).
- Do the same one step earlier: rank every light in the snapshot by the distance from the eye to its snapped position less its radius (how far the edge of its reach is from the eye; a light whose reach covers the eye ranks first), ties by key; a light lit last frame counts as a margin nearer (pick the margin, e.g. 1 m like `SHADOW_HOLD`, and say why), so it isn't swapped out for one barely nearer. Keep the chosen set as render state, like the shadow slots. Shadow slots are then assigned among the chosen lights, as now. Say in the Handoff whether a light entering or leaving the set needs a fade, and why or why not.
- Rendering never feeds back into the simulation; frames render in snapshot order, so the choice is deterministic across runs.
- Document the rule in SPEC 7.5 (and wherever the eight-light cap is stated), and fix the WP-0018 bullet's "whatever their order in the snapshot" to match.
- Goldens: the demo and the render tests likely have no frame with more than eight lights; add a render test that has.

## Deliverables
- Nearest-first light choice with a hold margin; render tests; SPEC 7.5.

## Steps
- [ ] Rank lights by reach distance with a hold margin; shadows assigned among the chosen.
- [x] Render tests; goldens; SPEC.

## Acceptance criteria
1. A render test with twelve lights lights the eight nearest by reach distance (checked on the chosen set and on a golden), whatever their order in the snapshot, and a shadowed light beside the eye placed last in the snapshot still gets its shadow.
2. A test moving the camera slowly along a row of lights shows each light enters or leaves the chosen set at most once per crossing of the margin (no frame-to-frame flicker).
3. Existing goldens are unchanged (no scene in them has more than eight lights); `make crawl-tour` meets SPEC 8.6 and its numbers are in the Handoff.
4. `make lint` and `make test` pass.

## Verify
```
cargo test -p oxel-render
cargo test -p oxel-demo
```

## Out of scope
- Raising `MAX_LIGHTS`, clustered or tiled lighting, per-light priorities set by the game.

## Progress log
- 2026-11-08 23:56 [runner] round 1 started for builder code
- 2026-11-09 00:01 [builder claude-opus-low] nearest-first light choice with 1 m hold, render tests, golden lights-nearest, SPEC 7.5; crawl-tour 7.23/0.46 vs naive 8.23/0.48
- 2026-11-09 00:03 [runner] builder session ran on claude-opus-low
- 2026-11-09 00:03 [runner] verification skipped: the builder's wpo verify passed on this tree (only the WP file changed since)
- 2026-11-09 00:05 [runner] reviewer session ran on claude-opus-high
- 2026-11-09 00:05 [runner] review 1 requested changes: R1-F1
- 2026-11-09 00:05 [runner] round 2 started for builder code
- 2026-11-09 00:05 [runner] continuing builder session acd3ec61-a8f9-4b87-be76-ac39e47f0772 on claude-opus-low (67,615 tokens of context)
- 2026-11-09 00:05 [builder claude-opus-low] round 2: Try it filter fixed, distinct fifth order, light count capped
- 2026-11-09 00:07 [runner] builder session ran on claude-opus-low
- 2026-11-09 00:07 [runner] verification skipped: the builder's wpo verify passed on this tree (only the WP file changed since)
- 2026-11-09 00:08 [runner] reviewer session ran on claude-opus-high
- 2026-11-09 00:08 [runner] verified and review passed; done

## Review
### Review 1, round 1 (claude-opus-high for review, 2026-11-09 00:05)
RULING: there were no open findings in the ledger.

FINDING R1-F1 BLOCKING docs/plan/wp/WP-0019-nearest-lights.md:58
  Basis: The review rules in the prompt say: "Check that the WP's '## Try it' section gives commands that exist and would show the work (a wrong or missing command is BLOCKING)." I ran `cargo test -p oxel-render --test shadows lights` and got: `running 2 tests` / `test the_four_nearest_lights_cast_shadows_whatever_the_order ... ok` / `test lights_enter_and_leave_once_per_crossing ... ok` / `5 filtered out`.
  Problem: The filter `lights` doesn't match `the_eight_nearest_reaches_are_lit_whatever_the_order`, whose name has "lit", not "lights". That test is the twelve-light one: it checks the chosen set, compares against the `lights-nearest.png` golden, and checks the shadow of a light placed last in the snapshot. So the command the Try it section gives never runs the test behind the golden it tells the reader to look at, or the main work for acceptance criterion 1. The test passes when run directly (7/7 in `--test shadows`).
  Fix: Change the command to `cargo test -p oxel-render --test shadows -- nearest_reaches lights_enter`, or use a filter that matches both new tests.

FINDING R1-F2 NON-BLOCKING crates/oxel-render/tests/shadows.rs:326-327
  Basis: This is a test gap for acceptance criterion 1 ("whatever their order in the snapshot").
  Problem: `(0..12).rev()` and `vec![11, 10, 9, 8, 7, 6, 5, 4, 3, 2, 1, 0]` are the same order. The test runs four distinct orders, not the five the Handoff claims.
  Fix: Replace the duplicate with another permutation, for example one that interleaves near and far lights and keeps light 0 last.

FINDING R1-F3 NON-BLOCKING crates/oxel-render/src/renderer.rs:825
  Basis: The light count sent to the GPU is no longer capped. The old code passed `frame.lights.len().min(MAX_LIGHTS)`.
  Problem: `chosen` filters the snapshot with `lit.contains(&l.key)`. If two snapshot lights share a key, `chosen.len()` can go over 8. `lights.iter_mut().zip(&chosen)` silently truncates, but the shader's light count would still be over 8, so it would index past its 8-element array. This is hypothetical, since keys are entity keys and should be unique, so it isn't blocking.
  Fix: Pass `chosen.len().min(MAX_LIGHTS)`, or build `chosen` with `.take(MAX_LIGHTS)`.

FINDING R1-F4 NON-BLOCKING docs/plan/wp/WP-0019-nearest-lights.md:30
  Basis: The WP file doesn't match the work.
  Problem: The step "Rank lights by reach distance with a hold margin; shadows assigned among the chosen." is still `[ ]`, but `choose_lights` and the renderer change implement it.
  Fix: Tick the step.

Checked with no problems found:
- **Ranking:** `choose_lights` (shadow.rs:38) ranks by distance minus radius, minus `LIGHT_HOLD` for held lights, breaks ties by key and returns keys in ascending order. That matches the Context and SPEC 7.5.
- **Renderer:** it keeps snapshot draw order, so scenes with eight or fewer lights render as before. Shadow slots are assigned only among the chosen lights. The state lives in `lit_lights` and never feeds back into the simulation.
- **Determinism:** nothing in it uses hashing, wall-clock time or transcendental functions.
- **SPEC:** the new 7.5 bullet and the reworded shadow bullet match the code. The only other "8 lights" in SPEC.md, at line 42, is a content budget, not the renderer cap.
- **Criterion 2 test:** the sway case sits exactly on the light 0 / light 8 tie at z = -8, with a difference of about 0.78 m, inside the margin.
- **Golden:** I looked at `lights-nearest.png`. The far blue light lights the end of the corridor, and the post casts a shadow from the near light.
- **Existing goldens:** none changed (`git status` shows only the new PNG).
- **Checks:** `cargo test -p oxel-render --test shadows` passed 7/7, the unit test `the_eight_nearest_reaches_are_lit_with_a_hold` passed, and `make lint` is clean.
- **Not checked:** I didn't run `make crawl-tour` because it isn't on the allowed list. The Handoff's numbers (crawl 7.23% against 8.23% naive, shimmer 0.46%) meet SPEC 8.6 as stated.

VERDICT: CHANGES_REQUESTED
### Review 2, round 2 (claude-opus-high for review, 2026-11-09 00:08)
**RULING R1-F1 RESOLVED:** The Try it command now runs both new tests. I ran `cargo test -p oxel-render --test shadows -- nearest_reaches lights_enter` and got `running 2 tests` / `test the_eight_nearest_reaches_are_lit_whatever_the_order ... ok` / `test lights_enter_and_leave_once_per_crossing ... ok` / `2 passed; 0 failed; ... 5 filtered out`.

I have no new findings.

R1-F4 is still unaddressed, though it was a non-blocking finding and I'm not raising it again under a new id. The builder's answer says "ticked steps", but `docs/plan/wp/WP-0019-nearest-lights.md:30` still reads `- [ ] Rank lights by reach distance with a hold margin; ...`. Only the second step is ticked.

Checked with no problems found:
- **R1-F2 (fixed):** The fifth order is now `[5, 11, 2, 8, 10, 1, 7, 4, 9, 3, 6, 0]`, so all five orders are distinct. Light 0 is last in three of the five, which matches the Handoff's "last in most orders".
- **R1-F3 (fixed):** `renderer.rs:825` now passes `chosen.len().min(MAX_LIGHTS)` to the shader.
- **Sway case in criterion 2:** I worked the distances out by hand. At z = -7.6, light 0 is 7.757 m from the eye and light 8 is 8.542 m. At z = -8.4 the two are reversed. Lights 1 to 7 are always nearer than both. So the eighth place swaps on every frame without the hold, and the 0.78 m difference stays inside the 1 m margin. The test really does exercise the hold.
- **Light position state:** `light_state` (renderer.rs:745-810) now records every light in the snapshot, not only the first eight. It is rebuilt each frame, so lights that leave the snapshot are dropped and the map can't grow without bound.
- **`FrameInfo::lit`:** the only place `FrameInfo` is built is renderer.rs. `headless.rs`, `profile.rs` and `viewmodel.rs` only read it, so the new public field breaks none of them.
- **SPEC:** a search for the light cap (`eight lights|8 lights|MAX_LIGHTS|up to eight|lights per`) finds only the new 7.5 bullet. The shadow bullet no longer says "whatever their order in the snapshot" without qualification: it now says "among the lit ones".
- **Golden:** I looked at `lights-nearest.png`. Warm pools of light run along the corridor, the blue 12 m light reaches its far end, and there is a dark area beside the post near the eye.
- **Checks:** `cargo clippy -p oxel-render --all-targets --locked -- -D warnings` is clean. `git status` shows only the WP's own files plus the new PNG, so no existing golden changed.
- **Determinism:** nothing uses hashing or wall-clock time. Sorting uses `total_cmp`, then the key.
- **Not run by me:** `make crawl-tour`. Its numbers are taken from the Handoff (crawl 7.23% anchored against 8.23% naive, shimmer 0.46%).

VERDICT: PASS

## Try it
```
cargo test -p oxel-render --test shadows -- nearest_reaches lights_enter
```
Look at `crates/oxel-render/tests/golden/lights-nearest.png`: twelve lights down a corridor; the far blue light with a 12 m radius is lit (its reach is nearer than lights 7 to 11), and the post beside the eye casts the near light's shadow although that light is last in the snapshot.

## Handoff
- `oxel_render::shadow::choose_lights` ranks every light by reach distance (eye to snapped position less radius, ties by key); a light lit last frame counts as `LIGHT_HOLD` = 1 m nearer, the same metre as `SHADOW_HOLD` for the same reasons (above grid snap, carried-light bob and torch radius flicker; below torch spacing). The renderer keeps the chosen set across frames (`lit_lights`), draws the chosen lights in snapshot order (so scenes with up to eight lights render exactly as before), assigns shadow slots among them, and reports the set in `FrameInfo::lit`.
- No fade on entering or leaving: with the margin a swap only happens once eight other reaches are nearer the eye, so the swapped light lights little of the view, and fading one out would mean drawing a ninth light (raising `MAX_LIGHTS` is out of scope). SPEC 7.5 says so.
- Tests: unit `the_eight_nearest_reaches_are_lit_with_a_hold`; render `the_eight_nearest_reaches_are_lit_whatever_the_order` (five orders, set and golden `lights-nearest.png`, light 0 beside the eye last in most orders keeps shadow slot 0; on the old `take(8)` code the set is wrong) and `lights_enter_and_leave_once_per_crossing` (441 frames in 5 cm steps along twelve lights: each light changes membership exactly once if it ends on the other side, else never; 40 frames swaying +-0.4 m about the tie point of lights 0 and 8: no change, which fails without the hold).
- Existing goldens untouched (no golden file changed; `cargo test -p oxel-render --test shadows` all pass).
- `make crawl-tour`: anchored 720 frames, crawl 7.2339%, shimmer 0.4606%, 70 rebases; naive crawl 8.2278%, shimmer 0.4847%. Anchored is no worse than naive and shimmer is under 0.5%, as SPEC 8.6 asks.
