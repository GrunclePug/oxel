---
id: WP-0014
title: Keep the third-person pivot out of colliders
milestone: M2
lane: m2
status: done
depends_on: [WP-0013]
builder: code
reviewer: review
owns: [crates/oxel-core/src/camera.rs, SPEC.md, games/demo/tests/**]
delegate: none
mode: single
skills: []
---

## Goal
`ThirdPersonRig` never puts its pivot (the head point the boom hangs from) inside a collider: under a ceiling lower than the pivot plus the camera's radius, the pivot drops to where the camera sphere fits, so a game can set the pivot at the character's real head height.

## Context
- `ThirdPersonRig::update_blended` (`crates/oxel-core/src/camera.rs`) builds `head = body + Y * pivot.y` and casts from it: head to shoulder, then shoulder back along the boom. It never checks `head` itself, so a camera sphere (`radius`, default 0.2 m) centred there can sit in a ceiling or a fixture above a short character. SPEC 5.13 "Collision" says the boom is cast from the head to the shoulder, then back to the camera.
- Found in a game: a 1.55 m character with the pivot at her head (1.5 m) walks under a fixture at 1.6 m; her capsule fits, the camera sphere at the pivot reaches into it, and the walkthrough's "camera stays out of walls" check fails. The game had to lower its pivot to 1.35 m (chin height) to keep the sphere inside the capsule.
- The fix: before the shoulder cast, cast the camera sphere from a point inside the body up to `head` (`body` is the feet; a start at `body + Y * (radius + SKIN)` sits inside any capsule at least `radius` wide; pick it and say why in a comment), and use the hit, less `SKIN`, as the head point when there is one. Same closure, same `SKIN` margin as the other casts. The pivot drops at once and comes back by itself as the ceiling ends; say in the Handoff whether a capped rise (as the boom recovers) is needed and why.
- `oxel-core` does not depend on physics: the cast stays the game's closure.
- Update SPEC 5.13 "Collision" to name the upward cast (the user approved this fix).

## Deliverables
- The upward pivot cast in `update_blended`, with unit tests in `camera.rs` next to the existing boom tests.
- SPEC 5.13 updated.

## Steps
- [x] Add the upward cast; unit tests (low ceiling, clear, ceiling exactly at the pivot).
- [x] Run the demo's goldens; SPEC.

## Acceptance criteria
1. With a ceiling at 1.6 m and the pivot at 1.5 m (radius 0.2), the returned camera sphere never overlaps the ceiling, in a unit test with a closure that models the ceiling.
2. With nothing overhead the camera is exactly where it was before (unit test against the old formula), so every existing golden and dump in the workspace is unchanged.
3. The pivot comes back to its full height on the first tick the ceiling is gone (or at the capped rate the Handoff justifies), shown by a unit test.
4. `make lint` and `make test` pass.

## Verify
```
cargo test -p oxel-core
cargo test -p oxel-demo
```

## Out of scope
- Changing the default pivot, boom or radius; first-person eye placement.

## Progress log
- 2026-11-08 19:41 [runner] round 1 started for builder code
- 2026-11-08 19:42 [builder claude-opus-low] Pivot cast, tests and SPEC done; verifying
- 2026-11-08 19:42 [builder claude-opus-low] Goldens via verify
- 2026-11-08 19:45 [runner] builder session ran on claude-opus-low
- 2026-11-08 19:45 [runner] verification skipped: the builder's wpo verify passed on this tree (only the WP file changed since)
- 2026-11-08 19:49 [runner] reviewer session ran on agy-opus-5.5-high
- 2026-11-08 19:49 [runner] verified and review passed; done

## Review
### Review 1, round 1 (agy-opus-5.5-high for review, 2026-11-08 19:49)
Let me find the physics side cast closure used by the Walker.
Waiting for the full test run to finish.
The workspace test run is still going. I'll finish the review once it completes.
No open findings in the ledger, so there is nothing earlier to rule on.

**What I checked and ran**

- **`make lint`:** passed (exit 0). Clippy ran with `-D warnings` and reported nothing.
- **`make test`:** passed (exit 0). Every target and doc test passed, including the demo goldens, the preview goldens, the `crawl.rs` stability tests and the walker/physics tests. That covers AC2's "every existing golden and dump in the workspace is unchanged" and AC4.
- **The Try it command:** `cargo test -p oxel-core camera` exists and ran 13 `camera::tests`, all passing, including the four new ones.
- **The cast itself (`camera.rs:123-133`):** it works out to `low + Y·(f·rise − SKIN)`, floored at `low`, which is the hit less a skin. Without a hit, `head` is the same expression as before, so the old position holds exactly (AC2).
- **Where the cast starts:** a sphere of radius r centred r + SKIN above the feet stays clear of the floor, even on slopes. Its clearance from the slope works out to (R − r)(1 − cosθ) + SKIN·cosθ, which is positive whenever the capsule radius R ≥ r. The comment's claim holds.
- **The real cast closure:** `Walker::step` (`walker.rs:220`) uses `Physics::sphere_cast` with `QueryFilter::default()`. The character is a kinematic shape moved by `move_shape`, not a collider in the world, so the cast starting inside the capsule doesn't hit the body itself.
- **AC1 (`a_low_ceiling_lowers_the_pivot`, camera.rs:465):** ceiling 1.6, pivot 1.5, radius 0.2. Over 40 ticks it asserts `cam.pos.y + radius <= 1.6` and that the camera sits at 1.39. Met.
- **AC3 (`the_pivot_returns_on_the_first_clear_tick`):** asserts `cam.pos.y == 1.5` exactly. Met. The Handoff's case against a capped rise is reasoned, as the WP asks.
- **The Try it claim:** the demo hall's ceiling is at 3.0 and its door lintel bottoms out at 2.4, both above pivot plus radius (1.8). The claim holds.
- **Determinism:** the change adds no transcendental functions, hash maps or clock reads.
- **Scope:** only paths the WP owns changed, plus the WP file. README and `Cargo.lock` are untouched.

FINDING R1-F1 NON-BLOCKING crates/oxel-core/src/camera.rs:465
  Basis: test gap. AC1 says the sphere "never overlaps the ceiling", but the test only checks pitch 0, where the boom stays level.
  Problem: with a negative pitch, the boom climbs toward the ceiling from the lowered pivot, and no test covers that. The existing boom cast should stop it, but nothing pins that down.
  Fix: loop `a_low_ceiling_lowers_the_pivot` over a few pitches, for example −0.6, 0 and 0.6, with the same overlap assertion.

FINDING R1-F2 NON-BLOCKING SPEC.md:371
  Basis: the spec should match the code.
  Problem: the spec says the cast starts "a radius above the feet", but the code starts it a radius plus `SKIN` above (`camera.rs:127`).
  Fix: say "a radius and a skin above the feet".

FINDING R1-F3 NON-BLOCKING crates/oxel-core/src/camera.rs:296
  Basis: this behaviour follows from the change and the WP doesn't mention it.
  Problem: `body_view` still measures fade distance to the full-height head, not the lowered one. Separately, under a low ceiling, the first blend tick out of first person moves the camera from the eye (1.6, never cast) straight down to the lowered pivot. Neither shows at the default boom, and first-person eye placement is out of scope.
  Fix: nothing needed now. Add a line to the Handoff, or a follow-up WP if a game hits it.

VERDICT: PASS

## Try it

Nothing to try by hand: the demo has no ceiling low enough to reach its pivot, so its view is unchanged; the behaviour is shown by the `camera::tests` unit tests (`cargo test -p oxel-core camera`).

## Handoff

- `update_blended` casts the camera sphere from `body + Y*(radius + SKIN)` up to the pivot before the shoulder cast; on a hit the head point is the hit less `SKIN`. The start is a radius plus a skin above the feet, so the sphere there lies inside any capsule at least a radius wide and the cast starts clear.
- Tests in `camera.rs`: `a_low_ceiling_lowers_the_pivot` (ceiling 1.6, pivot 1.5, radius 0.2; the sphere stays below the ceiling for 40 ticks and the boom still reaches 3 m), `a_ceiling_at_the_pivot_lowers_it_by_a_radius`, `the_pivot_returns_on_the_first_clear_tick`, `nothing_overhead_matches_the_old_formula` (an independent closed-form of the pre-change position; the existing `the_boom_sits_behind_the_shoulder` and blend tests pin old positions too, all unchanged).
- No capped rise: the pivot moves only vertically and only as far as the body itself moved under the ceiling, so it follows the character; a snap of at most the ceiling gap happens only when the ceiling ends, and the boom then still recovers at its capped rate. A cap would leave the pivot lagging below a head that is already clear, for no visible gain.
- SPEC 5.13 Collision names the upward cast.
