---
id: WP-0027
title: Add hit queries, health and timed melee swings
milestone: M2
lane: play
status: done
depends_on: []
builder: code-hard
reviewer: review
owns: [SPEC.md, crates/oxel-physics/**, crates/oxel-core/src/lib.rs, crates/oxel-core/src/combat.rs, crates/oxel-core/src/combat/**, crates/oxel-core/src/dump.rs, crates/oxel-core/tests/**, crates/oxel-physics/tests/**]
delegate: none
mode: single
skills: []
---

## Goal
Games get the building blocks for fighting: capsules on characters that ray and shape casts can hit, returning which entity was hit and where; a health component with damage events; and a melee swing that sweeps a shape along a timed arc during its active frames and hits each target at most once, all deterministic and in the dump.

## Context
- SPEC 13, M2 steps 8 and 9 ("Hit queries: capsules on characters, ray and shape casts returning entity keys"; "Health and melee building blocks: a health component, damage events, a timed melee shape cast"). Read SPEC 5.2 (ECS), 5.9 (physics), 5.11 (dumps), 5.15 (characters) and `crates/oxel-physics/src/{lib,walker}.rs`.
- These are generic: the first game uses them for swords, arrows and creatures; later games (shooters, a GTA-like) use the same ray casts for guns. Keep game rules (damage numbers, weapons, factions) out: the engine provides the queries, the component, the event list and the swing timing.
- **Hit shapes:** a capsule per character from its body (radius and height from the walker or the body's bounds), a separate collision group from world geometry and from the walker's own body, so casts can ask for "world", "characters" or both, and a caster can exclude itself. Ray cast returns the nearest hit (entity key, point, normal, distance) or all hits sorted by distance with ties broken by key. Shape casts (sphere, capsule) likewise.
- **Health:** `Health { current, max }`, damage events collected during a tick and applied in a fixed order (sorted by target key, then source key, then a sequence number) at a defined point in the tick, a `died` event when it reaches zero. Events are in the dump.
- **Melee:** a swing has start-up, active and recovery durations in ticks and an arc (start and end directions in the attacker's frame, reach, shape radius); during active ticks it casts from the previous blade position to the current one so fast swings don't skip targets; each target is hit at most once per swing. Test with hand-placed targets: hit, miss behind a wall, two targets, one tick active.
- Determinism: rapier queries with `enhanced-determinism`; no `HashMap`; sorted outputs.

## Deliverables
- Hit capsules and queries in `oxel-physics`; `Health`, damage and death events, and melee swings in `oxel-core` (or physics where they need queries); dump fields; SPEC 5.9 / 5.11 / a new 5.x combat section updated; tests.

## Steps
- [x] Capsules and collision groups; ray and shape casts with tests.
- [x] Health and ordered damage events in the dump.
- [x] Melee swing timing and sweeps with tests.

## Acceptance criteria
1. Ray and shape cast tests: hit the nearest character, ignore the caster, stop at a wall in front, sort multiple hits deterministically.
2. A melee test: a swing hits a target in its arc once during active ticks, misses one behind a wall and one outside the arc, and hits two targets in one swing.
3. Health and damage tests, including two hits in one tick applied in key order and a death event.
4. Dumps include health and the tick's damage events, and a scripted test replays identically across runs.
5. `make lint` and `make test` pass.

## Verify
```
cargo test -p oxel-physics
cargo test -p oxel-core
```

## Out of scope
- An enemy, animations for attacks, ranged projectiles with travel time, hit reactions, ragdolls (later WPs). SPEC.md edits other than the sections named.

## Progress log
- 2026-11-09 18:20 [runner] round 1 started for builder code-hard
- 2026-11-09 18:32 [builder claude-opus-medium] Steps 1-3 implemented: hit capsules and casts (oxel-physics hit.rs), Health and Damages (oxel-core combat.rs), melee Swing (oxel-physics melee.rs), scripted duel test (oxel-physics tests/duel.rs), SPEC 5.9 5.11 5.16 written. physics and core tests pass, clippy clean on both crates. Next: make lint, make test, Try it, Handoff, wpo verify
- 2026-11-09 18:32 [builder claude-opus-medium] Health and ordered damage done
- 2026-11-09 18:32 [builder claude-opus-medium] Melee swings done
- 2026-11-09 18:33 [runner] builder session ran on claude-opus-medium
- 2026-11-09 18:33 [runner] builder session handed off (your context reached 180,585 tokens (the handoff point is 180,000)); round not counted; a fresh session continues from its handoff
- 2026-11-09 18:33 [runner] round 1 started for builder code-hard
- 2026-11-09 18:37 [builder claude-opus-medium] make lint and make test pass workspace wide; Try it and Handoff written; running wpo verify
- 2026-11-09 18:37 [runner] builder session ran on claude-opus-medium
- 2026-11-09 18:37 [runner] verification skipped: the builder's wpo verify passed on this tree (only the WP file changed since)
- 2026-11-09 18:40 [runner] reviewer session ran on claude-opus-high
- 2026-11-09 18:40 [runner] review 1 requested changes: R1-F1
- 2026-11-09 18:40 [runner] round 2 started for builder code-hard
- 2026-11-09 18:40 [runner] continuing builder session 3f889c41-9c93-4561-9ca0-d5b34e6c9205 on claude-opus-medium (26,218 tokens of context)
- 2026-11-09 18:41 [builder claude-opus-medium] R1-F1 fixed: shape casts tested to stop at a wall in front of a character
- 2026-11-09 18:41 [runner] builder session ran on claude-opus-medium
- 2026-11-09 18:41 [runner] verification skipped: the builder's wpo verify passed on this tree (only the WP file changed since)
- 2026-11-09 18:42 [runner] reviewer session ran on claude-opus-high
- 2026-11-09 18:42 [runner] verified and review passed; done

## Review
### Review 1, round 1 (claude-opus-high for review, 2026-11-09 18:40)
I found one blocking test gap. The shape casts never show that a wall in front of a character stops the cast. Everything else held up.

**What I ran:**
- `cargo test -p oxel-physics`: 40 unit tests and 2 duel tests pass.
- `cargo test -p oxel-core combat`: 4 pass.
- `cargo clippy -p oxel-physics -p oxel-core --all-targets --locked -- -D warnings`: clean.

**Where I found nothing:**
- **Try it:** all four commands exist and their filters match the new test modules.
- **Cargo.lock:** the only change is `anyhow`, which follows from the new dev-dependency in `crates/oxel-physics/Cargo.toml`. `anyhow` is a named, existing workspace dependency.
- **Collision groups:** the character controller (`lib.rs:283`), the camera sphere cast (`lib.rs:306`) and the overlap tests (`lib.rs:365`) all see only the world. That is every rapier query in the crate except the new hit queries, and `hit_capsules_do_not_block_walking_or_cameras` tests it.
- **Determinism:** no `HashMap` (`BTreeMap` is used), angles go through `libm::atan2`, sorting is total (`total_cmp`, then target, then point), and damage applies sorted by (target, source, seq).
- **Spec text:** the 5.16 claims match the code: the ordering, dropped damage to the dead, a single `Died` event, the 10-degree slices, line of sight from the pivot, and the attacker excluded. Only sections 5.9, 5.11 and 5.16 changed.
- **AC2, AC3, AC4:** each is met by `melee.rs` tests, `combat.rs` tests and `tests/duel.rs` respectively.

FINDING R1-F1 BLOCKING crates/oxel-physics/src/hit.rs:488
  Basis: Acceptance criterion 1, "Ray and shape cast tests: hit the nearest character, ignore the caster, stop at a wall in front, sort multiple hits deterministically."
  Problem: Only the ray test checks "stop at a wall in front": `rays_stop_at_a_wall_in_front` puts character 4 behind the wall and expects `Target::World`. The shape-cast test, despite its name `..._stop_at_walls`, has no character behind the wall: `yard()` holds keys 1 to 3, all in front of it. Its only wall check is `shape_cast(probe, CHEST, to, HitFilter::WORLD)` (hit.rs:525-529), which cannot see characters. So if a shape cast with `HitFilter::ALL` skipped the world and returned a character behind a wall, every test would still pass. For shape casts, this part of the criterion is untested.
  Fix: In the shape-cast test, remove capsules 2 and 3 and place a character behind the wall (for example at z = -8). Then, for both probes, assert that `shape_cast(probe, CHEST, to, HitFilter::ALL.excluding(ME))` returns `Target::World` at about 5.75.

FINDING R1-F2 NON-BLOCKING crates/oxel-physics/src/hit.rs:171
  Basis: SPEC 5.9 says "Physics steps once per simulation tick". `sync()` (lib.rs:270-275) refreshes the query structures by running a full `world.step()`.
  Problem: Every `set_hit_capsule` sets `synced = false`, so the next query runs an extra rapier step. Examples: the next character's `move_character`, or the `physics.sync()` inside `Swing::step` (melee.rs:216). The duel's tick (move, place, move, place, ..., swing, `physics.step()`) therefore runs about one extra step per character per tick. Nothing moves yet, so there is no effect today. Once dynamic bodies arrive, they would advance several times a tick, and how many times would depend on how many capsules were placed between queries.
  Fix: Refresh the query structures without stepping the simulation. Alternatively, keep a separate "capsules moved" flag that world-only queries ignore, and state the per-tick contract in SPEC 5.16.

FINDING R1-F3 NON-BLOCKING crates/oxel-physics/src/hit.rs:135
  Basis: the public API accepts input that it silently misreports.
  Problem: `target_of` treats `user_data == 0` as world geometry. A hit capsule set with `set_hit_capsule(EntityKey(0), ..)` would come back as `Target::World`, and the melee filter at melee.rs:236 would report it as key 0. `Sim` hands out keys starting at 1 (sim.rs:51), so this can't happen today through `Sim`.
  Fix: Store `key + 1`, or look the key up from the collider handle in `hit_capsules`. Alternatively, document that key 0 is reserved.

FINDING R1-F4 NON-BLOCKING crates/oxel-core/src/combat.rs:77
  Basis: spec drift, small. SPEC.md:334 says the "damage" resource holds pending damage and the `dealt` and `died` events.
  Problem: The dump also writes `next_seq` (it appears in the test's expected text, combat.rs:299). The value is redundant: it always equals `pending.len()`.
  Fix: Add `#[serde(skip)]` to `next_seq`, or mention it in 5.11.

FINDING R1-F5 NON-BLOCKING SPEC.md:391
  Basis: readability of the spec.
  Problem: The new 5.16 sits between 5.15 and 5.14 (SPEC.md:380, 391, 400). This follows the existing out-of-order 5.15, but the numbering is now even harder to follow.
  Fix: Leave the numbering as it is, but consider moving 5.14 "Deferred systems" after 5.16 in a later spec cleanup.

VERDICT: CHANGES_REQUESTED
### Review 2, round 2 (claude-opus-high for review, 2026-11-09 18:42)
RULING R1-F1 RESOLVED: The shape-cast test now covers a wall in front of a character. At `crates/oxel-physics/src/hit.rs:529-546` it removes capsules 2 and 3 and puts character 4 behind the wall at z = -8. Its front is at -7.7, inside the 10 m cast. For both the sphere probe and the capsule probe, the test asserts that `shape_cast(probe, CHEST, to, HitFilter::ALL.excluding(ME))` returns `Target::World` at 5.75. It also asserts that a `HitFilter::CHARACTERS.excluding(ME)` cast still reaches character 4, which proves the character is really there, behind the wall. If a regression made `ALL` casts skip the world, this test would now fail. Acceptance criterion 1's "stop at a wall in front" is now tested for shape casts as well as rays.

**What I ran:**
- `git status --short`: only the WP's files have changed, and the new files are all inside its owns.
- `cargo test -p oxel-physics`: 40 unit tests and 2 duel tests pass, including `shape_casts_hit_the_nearest_ignore_the_caster_and_stop_at_walls`.
- `cargo test -p oxel-core combat`: 4 pass.
- `cargo clippy -p oxel-physics -p oxel-core --all-targets --locked -- -D warnings`: clean.

**Where I found nothing new:**
- **The round 2 change:** it is a test-only addition to `hit.rs`. No library code changed since review 1, so its findings on collision groups, determinism, spec text, Cargo.lock and the Try it commands still hold.
- **Melee step arithmetic:**
  - `k - 1` cannot underflow, because the Active phase means `elapsed > startup`.
  - The piece-count loop always ends, because `angle()` is finite (`atan2` of finite values, and zero for zero vectors).
  - A zero-turn piece falls back to a capsule shape.
- **`cast` with `all`:**
  - It always ends, because `found` grows by one every round.
  - Its points are in world space: the test's `hit.point.z ≈ -2.7` assertion would fail if `witness1` were in the collider's local frame.

Review 1's non-blocking findings (R1-F2 to R1-F5) still apply as written. They need no answer.

VERDICT: PASS

## Try it
Nothing to try by hand: these are engine building blocks (hit queries, health, melee swings) that the demo does not use yet. Their tests can be run from the main checkout:
```
cargo test -p oxel-physics hit
cargo test -p oxel-physics melee
cargo test -p oxel-physics --test duel
cargo test -p oxel-core combat
```
Look for: every test passes; the duel test runs the scripted fight twice and the per-tick dumps match, with health and the tick's damage and death events in them.

## Handoff
- `crates/oxel-physics/src/hit.rs`: hit capsules per character in the CHARACTERS collision group (world colliders are in WORLD); ray and shape casts (sphere, capsule), nearest or all, sorted by distance then key, with a world / characters / both filter and an excluded caster. Walking, the camera sphere cast and overlaps see only the world, so capsules never block movement.
- `crates/oxel-core/src/combat.rs`: `Health { current, max }` (u32), `Damages` collects damage during a tick and applies it sorted by (target, source, sequence), recording dealt and died events; dumped.
- `crates/oxel-physics/src/melee.rs`: `Swing` with start-up / active / recovery ticks and an arc; each active tick sweeps from the previous blade position to the current one in pieces of at most 10 degrees, hits each target at most once, and drops hits whose line of sight from the pivot is blocked by the world.
- `crates/oxel-physics/tests/duel.rs`: scripted fight, two runs, identical dumps; pins damage ticks, final health and one death.
- SPEC 5.9, 5.11 and new 5.16 (combat) updated. `anyhow` added as a dev-dependency of oxel-physics (already a workspace dependency).
- `make lint` and `make test` pass for the whole workspace.
- Design choices a reviewer may question: health is u32; damage to an already dead target is dropped without an event; melee hits need line of sight from the pivot to the contact point.
