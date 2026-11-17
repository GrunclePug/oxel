---
id: WP-0095
title: Let a creature get hit, lunge and fight as a hostile
milestone: M4
lane: creatures
status: done
depends_on: [WP-0094, WP-0117]
builder: code-hard
reviewer: review
owns: [crates/oxel-physics/src/hit.rs, crates/oxel-physics/src/melee.rs, crates/oxel-physics/src/lib.rs, crates/oxel-physics/tests/**, crates/oxel-core/src/hostile.rs, crates/oxel-core/src/combat.rs, crates/oxel-core/src/save.rs, crates/oxel-core/src/dump.rs, crates/oxel-core/tests/**, crates/oxel-nav/src/npc.rs, crates/oxel-nav/src/door.rs, games/demo/**, SPEC.md, README.md, docs/**]
delegate: none
mode: single
skills: []
---

## Goal
A creature is hit across its whole long body, attacks with its lunge through the same damage path a human hostile's swing uses, behaves as a hostile (notice, chase, fight, flee), and saves and dumps like any character. The demo shows one in its own scenario.

## Context
- Follows WP-0094 (creature walking and navigation). SPEC 5.16 (hit capsules, health, melee: `Swing`, `Damages`, hit queries with a `HitFilter`), 5.16.1 (hostile behaviour, hostile `Kind`, `npc::move_to`), 4 (saves and dumps).
- **Hit shapes:** hit storage holds one upright collider per entity today. A creature needs several (for example head and body). Store multiple shapes per entity deterministically (stable order), exclude all of them when the creature itself casts (self-exclusion), remove all of them with the entity, and keep one hit per swing per target however many of its shapes a swing touches. Tests for each.
- **The lunge:** the attack uses WP-0093's lunge clip: its reach, timing and damage window come from the clip's recorded strike frame and game-set stats, never from posed bones (the simulation never reads render state). Any forward displacement during the lunge is a simulation motion with its own collision, not the clip's root motion.
- **Animation events (decided with Sol, 2026-11-14).** WP-0093 records the lunge's strike tick only in a RON comment and `oxel_tool::anims::CREATURE_STRIKE_TICK`; `AnimData` (`crates/oxel-asset/src/anim.rs`) has no field for it. Add optional named events to the animation format, `events: [(tick, "strike")]`: validated at build (tick within the clip, names unique per tick; define how events behave at the endpoints and across a loop), exposed on `AnimData` and through the generated typed IDs, written by `oxel anims` for the lunge (exactly one `strike` event on a combat lunge), and documented in SPEC 9.6. The field is omitted when empty, so every existing clip, dump and golden stays byte-identical (test it). Gameplay times the damage window from this immutable asset data, never from posed bones.
- **Behaviour:** the existing hostile behaviour drives the creature; species stats (health, damage, reach, speeds, flee threshold) stay in the game.
- **Saves and dumps:** walker, animation, behaviour, hit and attack state save and continue exactly, including mid-lunge.
- **Demo:** a separate scenario (its own script, pins and goldens) where a creature notices the player, chases, lunges and hurts her, and flees when hurt. Existing scenarios stay unchanged.
- SPEC wording: decide with Sol at the time, under the owner's standing instruction.

**Re-evaluation note (2026-11-16).** Round 1 found a real ownership omission in this WP. The approved animation-event requirement needs the deserialized `Anim` in `crates/oxel-asset/src/format.rs:183` and the direct `AnimData` constructors in `crates/oxel-tool/src/preview.rs:662`, `crates/oxel-render/src/renderer.rs:3046` and `crates/oxel-anim/src/tests.rs`. The schema rejects unknown fields, and adding `AnimData.events` requires updating those constructors. This is required integration work, not a new feature or a reason to escalate beyond `code-hard`.

The three paths not claimed by another unfinished WP are now in `owns`: `format.rs`, `preview.rs` and the animation tests. **Coordinator prerequisite before redispatch:** unfinished WP-0061 owns `crates/oxel-render/**`, including the fourth required path, `crates/oxel-render/src/renderer.rs`. This evaluation does not grant that overlapping path or change WP-0061. Resolve its ownership and ordering explicitly, then authorize WP-0095's renderer constructor update; the change there should only supply an empty event list for the existing synthetic clip. Do not send another builder into the same unresolved ownership gate.

After that prerequisite, keep the existing hit-shape and envelope fixes and implement animation events first, with focused validation, endpoint/loop and empty-event compatibility tests. Then drive the lunge from immutable clip events through `Swing` and `Damages`, add the hostile encounter, and prove save continuation and replay before capturing its lunge golden. Species tuning remains in the game; posed bones never drive simulation. The builder log reports the partial test results in the Handoff, but there is no attempt-1 verify log: full WP verification is still due. The Goal, acceptance criteria and Verify commands remain unchanged.

**Re-evaluation note (2026-11-16).** After round 2: split the reusable animation-event format feature from its creature-combat consumer. The builder followed the explicit ownership prerequisite above; the second stop is an unresolved orchestration contract, not evidence that `code-hard` cannot implement the feature. The checkout still gives unfinished WP-0061 the renderer, and WPO lint also reports unordered overlap in the demo and documentation. Another prose-only prerequisite followed by immediate builder redispatch would repeat the same stop. This split requires coordinator action before either builder starts; it does not grant any overlapping path here.

- **First: "Add validated animation events and record the creature strike"** (new WP, builder `code-hard`, reviewer `review`, depends on WP-0094). Move ownership of `crates/oxel-asset/src/anim.rs`, `crates/oxel-asset/src/build.rs`, `crates/oxel-asset/src/format.rs`, `crates/oxel-asset/tests/**`, `crates/oxel-tool/src/anims.rs`, `crates/oxel-tool/src/preview.rs` and `crates/oxel-anim/src/tests.rs` from WP-0095 to this prerequisite. It also needs `games/demo/assets/anim/yard_wolf_lunge.ron`, `SPEC.md` (9.6/10), `README.md` and `docs/**`. The coordinator must explicitly authorize `crates/oxel-render/src/renderer.rs` in its owns and session contract, limiting that change to the synthetic clip's empty event list. Implement build validation, generated typed-ID access, endpoint/loop semantics and tests, empty-event byte compatibility, all constructor updates and the generated lunge's exactly one `strike` event. Merge this complete, compiling integration before gameplay consumes it.
- **Second: retain WP-0095, "Let a creature get hit, lunge and fight as a hostile"** (builder `code-hard`, reviewer `review`, depends on WP-0094 and the new event WP). Keep the existing hit-shape, envelope, dimension-validation, caching and radius-regression changes here. Retain its physics, core, navigation and demo ownership, plus SPEC/README/docs for combat; remove the engine animation paths transferred above. The event WP's exact lunge-asset ownership precedes this WP's `games/demo/**`. Keep the Goal and acceptance criteria 1–4 verbatim: event-driven `Swing`/`Damages`, hostile encounter, chase/mid-lunge/flee continuation, fresh-process replay, pins, inspected golden and unchanged existing evidence all remain due. Full required verification remains due.
- **Coordinator ordering:** before dispatch, check for dependency cycles and establish event WP -> WP-0095 -> WP-0061, retaining WP-0061's existing prerequisites and adding WP-0095 as a prerequisite. This serializes its broad renderer/demo/SPEC/docs ownership after both features. Record the renderer authorization and regenerate session write contracts; a Context note alone is insufficient. This evaluator cannot edit WP-0061 or create the new WP. Do not dispatch another WP-0095 builder against the current contract.

The inspected diff contains only the existing partial implementation and WP documentation; animation events and the encounter are absent. Session logs confirm the two ownership stops. No attempt verification log exists, so prior handoff test counts are partial evidence, not full WP verification. No capability escalation, new crate or owner design decision is needed for this split.

**From WP-0094's review (2026-11-16, coordinator).** WP-0094 gave creatures `Walker::envelope` shapes. Its reviewer left these for this WP, which is the first to drive creatures through those paths. Fix each one here and test it:
- **Doors on envelopes:** `oxel-nav`'s resident door stepping (`crates/oxel-nav/src/door.rs` around 273 and 795, `npc::step_with_doors`) still passes capsules to `step_door`, although SPEC says mixed `Walker::envelope` snapshots feed `step_door_envelopes`. Move it to envelopes.
- **R1-F1, capsule assumptions:**
  - `local_clear_from` (`crates/oxel-nav/src/npc.rs` around 921) skips the physics sweep entirely for wide creatures.
  - `overlaps_capsule` builds a sphere that reaches below the feet.

  Make both correct for creature envelopes before creatures use them in combat or door stepping.
- **R1-F2:** the agent-radius test (`npc.rs` around 1186) can't fail on the agent radius it's named for, because body collision already keeps it clear. Make it able to fail.
- **R1-F3:** `yard_wolf()` (`games/demo/src/creatures.rs` around 11) rebuilds the whole asset set on every spawn. Build it once.
- **R1-F4:** a save can carry a negative or NaN creature size past validation, which could panic later, and `Capsule` (`crates/oxel-physics/src/lib.rs` around 69) has the same gap. Reject such values when loading, with a clear error, and test it.

**Split applied (2026-11-16 19:55, coordinator).** The evaluator's split is accepted.
- **WP-0117:** "Add validated animation events and record the creature strike" owns the animation format, `AnimData` constructors, `oxel anims`, the lunge clip and the renderer's synthetic-clip update.
- **This WP:** depends on WP-0117 and keeps the hit shapes, envelope, door, dimension validation, caching and radius-regression changes already in this checkout. It consumes the `strike` event for `Swing` and `Damages`, plus the hostile encounter, continuation, replay, pins and golden.
- **Ordering:** WP-0061 now depends on WP-0095, so the renderer and the broad demo, SPEC and docs paths are serialized after both. Goal and acceptance criteria are unchanged.

## Deliverables
- Multiple hit shapes per entity, the creature lunge attack, hostile behaviour for creatures, saves and dumps, the demo scenario, SPEC text.

## Steps
- [x] Multiple hit shapes with self-exclusion, removal and one hit per swing.
- [x] Coordinator: resolve the renderer constructor ownership with WP-0061 and authorize it before redispatch (split into WP-0117; WP-0061 ordered after).
- [x] Animation events moved to WP-0117 (dependency).
- [x] Generate the lunge's single `strike` event; time its `Swing` from clip data and game stats, with self-exclusion and once-per-target damage tests through `Damages`.
- [x] Drive the creature through notice, chase, fight and flee with the existing hostile behaviour and navigation.
- [x] Save and dump walker, animation, behaviour, hit and attack state; prove identical continuation while chasing, mid-lunge and fleeing, including a fresh-process replay.
- [x] Add the separate encounter script and position pins; capture and inspect its lunge golden while preserving all existing scenarios and evidence.
- [x] Document animation events and creature combat in SPEC and README; run the required format, lint, test, binary build and WPO verification checks.

## Acceptance criteria
1. Tests: a swing or arrow hits the creature's head and body shapes; its own lunge never hits itself; one lunge damages a target at most once; removing the creature removes every shape.
2. In the demo scenario it notices, chases, lunges (damaging the player through the existing path) and flees when hurt; positions pinned at several ticks; a golden of the lunge, inspected.
3. Saves while chasing, mid-lunge and while fleeing continue identically (dumps equal); dumps are identical across runs and in a fresh process.
4. Existing scenarios, pins, goldens and dumps are unchanged. `make lint` and `make test` pass.

## Verify
```
make lint
make test
```

## Out of scope
- Packs, herding or species behaviour (the game's); creature foot planting.

## Progress log
- 2026-11-16 19:32 [runner] round 1 started for builder code-hard
- 2026-11-16 19:34 [builder gpt-sol-high] Animation events require crates/oxel-asset/src/format.rs, currently outside owns; request ownership expansion before event implementation. Continuing independent hit-shape and envelope fixes.
- 2026-11-16 19:37 [builder gpt-sol-high] Step 1 implemented: stable per-entity hit-shape vectors, full self-exclusion and removal, once-per-swing hits; projectile and melee regressions pass. Envelope, dimension validation and cached creature bounds fixes implemented. Physics: 104 passed, 2 ignored; navigation: 51 passed, 7 ignored. Animation format ownership remains unresolved.
- 2026-11-16 19:38 [builder gpt-sol-high] make lint passed and cargo check -p oxel-demo --tests passed. New full-envelope local-clear regression passed. Required AnimData event field also needs constructor updates in crates/oxel-tool/src/preview.rs, crates/oxel-render/src/renderer.rs and crates/oxel-anim/src/tests.rs; these and crates/oxel-asset/src/format.rs need ownership expansion.
- 2026-11-16 19:39 [builder gpt-sol-high] Blocked on WPO ownership: authorize crates/oxel-asset/src/format.rs, crates/oxel-tool/src/preview.rs, crates/oxel-render/src/renderer.rs and crates/oxel-anim/src/tests.rs for animation events and required constructor updates. Step 1 and carried envelope fixes are implemented and tested; Try it and Handoff record progress, validation and remaining work. Radius mutation failed as intended and was restored. Full WP verify is not run because lunge and scenario criteria remain incomplete.
- 2026-11-16 19:39 [builder gpt-sol-high] Final navigation library run passed: 52 tests passed, 7 ignored; make fmt passed. Updated handoff evidence. Status remains blocked on four required ownership additions.
- 2026-11-16 19:39 [runner] builder session ran on gpt-sol-high
- 2026-11-16 19:39 [runner] builder reported blocked; a re-evaluation decides whether the block is real
- 2026-11-16 19:39 [runner] re-evaluating: its builder reported itself blocked
- 2026-11-16 19:45 [runner] evaluator session ran on gpt-sol-xhigh
- 2026-11-16 19:45 [runner] re-evaluation decided revise
- 2026-11-16 19:45 [runner] round 2 started for builder code-hard
- 2026-11-16 19:45 [builder gpt-sol-high] Round 2 audited the complete request and current ownership: WP-0061 is still todo and owns crates/oxel-render/**; renderer.rs remains outside this session write contract. The explicit coordinator prerequisite is unresolved. Set blocked and corrected Handoff to identify only the remaining renderer authorization; prior implementation preserved, no tests rerun. Coordinator must resolve ownership and ordering with WP-0061 and authorize the synthetic AnimData constructor update before redispatch.
- 2026-11-16 19:46 [runner] builder session ran on gpt-sol-high
- 2026-11-16 19:46 [runner] builder reported blocked; a re-evaluation decides whether the block is real
- 2026-11-16 19:46 [runner] re-evaluating: its builder reported itself blocked
- 2026-11-16 19:51 [runner] evaluator session ran on gpt-sol-xhigh
- 2026-11-16 19:51 [runner] re-evaluation decided split
- 2026-11-16 19:51 [runner] re-evaluation proposes splitting the WP; the orchestrator drafts the new WPs

- 2026-11-16 19:55 [orchestrator] split applied: events in WP-0117 (dependency); WP-0061 ordered after this WP; status changes_requested
- 2026-11-16 21:25 [runner] round 3 started for builder code-hard
- 2026-11-16 21:27 [builder gpt-sol-high] Integrated creature spawn, shared hostile navigation, clip-event lunge timing, hit shapes and rendering. Focused encounter test compiling; next pin transitions and verify continuation.
- 2026-11-16 21:30 [builder gpt-sol-high] Creature combat focused tests pass: 3 passed. Encounter reaches chase, lunge and flee; loaded continuation matches uninterrupted replay. Added creature-radius navigation, position pins and fresh-process capture/save test; capturing the new golden next.
- 2026-11-16 21:32 [builder gpt-sol-high] Event-driven lunge, hostile creature integration and saved continuation are implemented and focused tests pass.
- 2026-11-16 21:32 [builder gpt-sol-high] Creature notices, chases, lunges and flees after arrows; positions and damage pinned.
- 2026-11-16 21:33 [builder gpt-sol-high] Fresh-process dump replay and all three 60-frame saved screenshot continuations passed in 166.32 seconds. First capture inspected; camera turn moved before strike so the replacement golden shows the creature. Final evidence regeneration is running.
- 2026-11-16 21:35 [builder gpt-sol-high] Inspected the regenerated tick-200 golden: the wolf is clearly visible at its lunge strike. Separate script and position pins are complete; existing evidence files unchanged.
- 2026-11-16 21:37 [builder gpt-sol-high] WPO verification passed and release build passed. Final camera capture and fresh-process continuation test passed in 172.57 seconds. Running explicit full make test because verify reported lint and scoped checks only; tightened strike regression to assert first damage on the immutable asset event tick.
- 2026-11-16 21:40 [builder gpt-sol-high] Final WPO verify passed. Explicit make test stopped before launching crafting because its executable disappeared while concurrent verification ran build cleanup. Retrying make test alone; no test assertion failed in that run.
- 2026-11-16 22:15 [builder gpt-sol-high] Full make test passed: all workspace targets and doctests, including unchanged existing pins, dumps and goldens. Final lunge golden inspected; release build passed. Handoff records evidence and the resolved concurrent-cleanup test interruption.
- 2026-11-16 22:16 [runner] builder session ran on gpt-sol-high
- 2026-11-16 22:16 [runner] verification skipped: the builder's wpo verify passed on this tree (only the WP file changed since)
- 2026-11-16 22:16 [runner] independent review: routes of gpt models are left out (the builder's)
- 2026-11-16 22:20 [runner] reviewer session ran on claude-opus-high
- 2026-11-16 22:20 [runner] review 1 requested changes: R1-F1
- 2026-11-16 22:20 [runner] round 4 started for builder code-hard
- 2026-11-16 22:23 [builder gpt-sol-high] Separated hostile spawning from stepping; creature mesh now builds only for a spawned creature and fighters choose meshes by walker kind. Added human-hostile then Creature save continuation and head/rear Projectile regressions; focused tests running.
- 2026-11-16 22:23 [builder gpt-sol-high] Round 4 focused creature tests passed: 4 passed in 5.67 seconds, including mixed-input save continuation and actual head/rear projectile impacts. Release make build passed in 28.84 seconds. R1-F1 recorded fixed; running final WPO verification.
- 2026-11-16 22:24 [builder gpt-sol-high] Round 4 complete: creature tests 4 passed; hostile tests 8 passed including human encounter pins and slope save continuation; release build passed. WPO verify passed and set review. Handoff distinguishes focused round-4 tests from round-3 full workspace evidence. R1-F1 fixed; non-blocking R1-F2 projectile coverage added.
- 2026-11-16 22:25 [runner] builder session ran on gpt-sol-high
- 2026-11-16 22:25 [runner] verification skipped: the builder's wpo verify passed on this tree (only the WP file changed since)
- 2026-11-16 22:25 [runner] independent review: routes of gpt models are left out (the builder's)
- 2026-11-16 22:33 [runner] reviewer session ran on claude-opus-high
- 2026-11-16 22:33 [runner] verified and review passed; done

## Re-evaluation
### After round 1 (gpt-sol-xhigh, 2026-11-16 19:45)
Revised [WP-0095](/home/grunclepug/code/.worktrees/oxel/t3-47b7aa17-66e38d7585dff252/docs/plan/wp/WP-0095-creature-combat.md): added three missing owned paths and smaller steps, preserving every acceptance criterion.

The coordinator must resolve WP-0061’s renderer ownership before redispatch.

WP lint: 0 errors, 2 warnings (overlap and similarity). Diff check passed; no code changed.

DECISION: revise
### After round 2 (gpt-sol-xhigh, 2026-11-16 19:51)
Recorded the split, owned paths and dependencies in [WP-0095](/home/grunclepug/code/.worktrees/oxel/t3-47b7aa17-66e38d7585dff252/docs/plan/wp/WP-0095-creature-combat.md:35): animation events first, creature combat second, preserving all acceptance criteria.

The coordinator must authorize the renderer update and resolve ordering with WP-0061 before redispatch.

WP lint: 0 errors, 2 warnings. Diff check passed. No code changed; tests were not rerun.

DECISION: split

## Review
### Review 1, round 3 (claude-opus-high for review, 2026-11-16 22:20)
I found one blocking problem, so the verdict is CHANGES_REQUESTED.

There were no earlier findings in the ledger to rule on.

**Checks I ran:**
- **Try it:** the headless command from the WP ran in 24 s. The dumps show the creature chasing at tick 100, attacking at 200 and fleeing at 350 and 500. Player health is 80 and wolf health is 50, which matches the WP text.
- **Golden:** I looked at `creature-200.png` and `shot-000350.png`. The first shows the wolf facing the camera mid-lunge, the second shows it running away.
- **Strike timing:** the swing is stepped on the tick it is created, and the clip has `events: [(18, "strike")]` with length 48. So the first active tick falls at animation time 18, recovery is 27 ticks, and the swing ends with the clip. That matches the SPEC text and the strike test.
- **Carried fixes:** I checked each one against the diff:
  - doors now use envelopes;
  - `local_clear_from` sweeps the whole creature envelope;
  - the feet-plane overlap check now uses a cylinder;
  - the agent-radius test now uses physics that knows only the floor, so it can fail on the radius;
  - `yard_wolf()` keeps its envelope in a `LazyLock`;
  - saved sizes that are NaN or not positive are rejected.
- **Multi-shape storage:** I found no problems in removal, self-exclusion by key, `rebuild_queries` flatten, melee exclusion or input index 24.

FINDING R1-F1 BLOCKING games/demo/src/lib.rs:1112
  Basis: a defect reproduced on the real code path. Script `mixed.input.ron` (seed 17, ticks 200: `Visit` at 1, `Hostiles` at 2, `Creature` at 3):
  - Straight run: `target/release/oxel-demo headless --adapter software --script mixed.input.ron --ticks 150 --dumps 150 --save-at 50 save-50.ron --out straight`
  - Loaded run: the same command with `--load save-50.ron --out loaded`
  - `state-000150.ron` differs at line 210. The human Fighter's route path y is `0.02500009536743164` in the straight run and `0.025000095367431644` in the loaded one, and the same mismatch shows at line 1228. A saved game does not continue identically.
  Problem: `tick()` builds `creature_navigation` whenever `Creature` is pressed at the village. `hostiles::step` only spawns the wolf when no Hostile exists, so with human hostiles present no creature appears. Even so, every human hostile then navigates on the mesh baked for the wolf's envelope (`.or(self.navigation.as_ref())`). `load()` rebuilds that mesh only when `has_creature(sim)` is true, so a loaded game uses the human mesh and its paths diverge. Human hostiles navigating on a wolf-sized mesh is wrong even without a save.
  Fix: build `creature_navigation` with the same rule `load()` uses (when `has_creature(sim)` is true after the spawn). Pass both meshes to `hostiles::step` and pick per fighter: creature mesh for `walker.creature.is_some()`, human mesh otherwise. Add a regression with a Hostiles press, then a Creature press, then save, load and compare dumps.

FINDING R1-F2 NON-BLOCKING games/demo/src/creatures.rs:1409
  Basis: criterion 1 says "a swing or arrow hits the creature's head and body shapes". The wolf's own head and rear shapes are checked with `ray_cast`, not with a swing or arrow. The arrow test in `hit.rs:353` uses two generic spheres. The encounter proves an arrow hits the wolf somewhere (health 50), not which shape.
  Problem: no test fires a `Projectile` or `Swing` at the `place_hits` head capsule and the tail capsule separately.
  Fix: in `clip_strike_drives_damage_once_and_excludes_every_self_shape`, step a `Projectile` at z = -0.65 and at z = 0.65 against `place_hits`, as well as the ray casts.

VERDICT: CHANGES_REQUESTED
### Review 2, round 4 (claude-opus-high for review, 2026-11-16 22:33)
RULING R1-F1 RESOLVED: I rebuilt the release binary and re-ran the reviewer's reproduction with `mixed.input.ron` (seed 17: `Visit` at 1, `Hostiles` at 2, `Creature` at 3). I ran it straight with `--save-at 50`, then again with `--load save-50.ron`, to tick 150. The two `state-000150.ron` files are byte-identical. `tick()` (games/demo/src/lib.rs:1115) now spawns first and builds `creature_navigation` only when `has_creature(sim)` is true, the same rule `load()` uses at lib.rs:994. `hostiles::step` picks the mesh for each fighter by its walker kind, so human hostiles stay on the human mesh. The new regression `creature_press_after_human_hostiles_preserves_navigation_and_save` asserts `creature_navigation.is_none()`, which the old code would have failed, then compares every dump through tick 150. It passes.

Checks run this review, with their results:
- `make build`: passed. It recompiled oxel-demo, so the binary the builder left was older than round 4's last source edit.
- `cargo test -p oxel-demo --lib creature`: 4 passed.
- `cargo test -p oxel-demo --lib hostiles`: 8 passed, including the unchanged human encounter, the slope save test and the think-cost test.
- `cargo test -p oxel-demo --test headless encounter_golden`: 2 passed in 298 s. That covers the new `creature_encounter_golden_fresh_processes_and_save` (fresh-process dumps, the golden at tick 200, and loads at 100, 200 and 350) and the existing `hostile_encounter_goldens_fresh_processes_and_save`. This shows the round-4 split into spawn and step left the existing scenario unchanged.
- Self-exclusion: keys start at 1 (`Sim::next_key`), so `target_of` never treats a character as world geometry because of key 0. `sees(CHARACTERS)` in `sweep_piece` only reaches hit capsules, so excluding the attacker by `user_data` cannot drop world blockers.
- Try it: every command exists and runs.
- README, SPEC and Makefile claims: checked against the code. I found nothing wrong in this round's changes.

I found no new findings.

VERDICT: PASS

## Try it

```sh
make build
target/release/oxel-demo headless --adapter software --script games/demo/tests/scripts/creature.input.ron --shots 200,350 --dumps 100,200,350,500 --out target/creature-combat
cargo test -p oxel-demo --lib creature
cargo test -p oxel-demo --test headless creature_encounter_golden_fresh_processes_and_save
```

At tick 200 the wolf lunges; at 350 it flees after two arrows. The player
loses 20 health across two lunges; the wolf has 50 health after both arrows.
The tests pin positions and verify saves and fresh-process replay.

## Handoff

Round 4 fixes R1-F1: spawning happens before derived navigation is built, using
the same `has_creature` predicate as loading. Hostile stepping receives both
meshes and chooses by each fighter's walker kind. Pressing Creature after human
hostiles therefore leaves their human navigation intact. The new seed-17
regression presses Visit, Hostiles and Creature, confirms only the two human
hostiles exist with no creature mesh, saves at tick 50, then compares every
loaded and uninterrupted dump through tick 150. R1-F2 is also covered: real
Projectiles hit the authored head and rear capsules independently.

`cargo test -p oxel-demo --lib creature`: 4 passed, 0 failed (5.67 seconds).
The first compile caught a wrong field access in the new Projectile assertion;
it was corrected before this passing run. No existing evidence was regenerated.
`cargo test -p oxel-demo --lib hostiles`: 8 passed, 0 failed (8.48 seconds),
including the unchanged human encounter pins and slope save continuation.
`make build` passed (28.84 seconds). WPO verify passed: make lint, formatting,
scoped Clippy and ownership; status set to review. The full workspace test result
below is from round 3; this round ran the focused creature and hostile suites.

Round 3 consumes WP-0117 animation events. The game derives startup from the
immutable lunge strike event and recovery from clip length, using a three-tick
active window. Shared Swing hit history and Damages enforce self-exclusion and
one damage per target. The attack heading and lunge animation survive idle
navigation during wind-up and recovery. No posed-bone data drives simulation.

Creature fighters reuse Hostile/Fighter registration, dumps and saves. Their
three ordered hit shapes rebuild before combat queries and after loading;
navigation is baked for their envelope and rebuilt on load. Game-owned speeds,
health, reach and behaviour stats stay in the demo. Door occupancy now includes
fighter envelopes. Existing encounter inputs and evidence are unchanged.

Focused creature tests: 3 passed. The encounter test pins chase, attack and flee
positions and exactly 20 player damage. Chase, mid-lunge (including hit history)
and flee checkpoints compare loaded continuations with uninterrupted replay.
The creature regression overlaps two target shapes and every self shape through
Swing and Damages and proves only one damage, independent head/body queries,
and removal. The fresh-process test compares dumps and saved continuations
with screenshots. The final camera golden was inspected and clearly shows the
wolf at its strike. Its focused fresh-process test passed in 172.57 seconds.
Release build, WPO verification (format, lint and ownership), and the explicit
full `make test` (all workspace targets and doctests) passed. Existing scenarios,
pins, dumps and golden images passed without changing their reference files.

The first explicit full-test attempt stopped before launching crafting because
its executable disappeared during concurrent verification build cleanup. No
assertion failed in that attempt. Verification finished, then `make test` was
rerun alone and passed completely. Keep these build targets sequential.

Carried fixes from round 1 remain: stable collider vectors and full exclusion,
envelope door checks and local-clear sweeps, correct feet-plane overlaps,
dimension validation, cached creature bounds and the unmasked radius regression.
No version bump or commit was made; WPO owns those operations.
