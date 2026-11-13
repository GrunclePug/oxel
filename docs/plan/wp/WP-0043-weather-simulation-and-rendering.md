---
id: WP-0043
title: Simulate and render dynamic seeded weather
milestone: M3
lane: world
status: done
depends_on: [WP-0042]
builder: code-hard
reviewer: review
owns: [crates/oxel-core/src/weather.rs, crates/oxel-core/src/lib.rs, crates/oxel-core/src/sim.rs, crates/oxel-core/src/game.rs, crates/oxel-core/src/snapshot.rs, crates/oxel-core/src/save.rs, crates/oxel-core/src/interior.rs, crates/oxel-core/tests/**, crates/oxel-render/**, crates/oxel-tool/src/look.rs, crates/oxel-tool/examples/body_proto.rs, SPEC.md, games/demo/**]
delegate: none
mode: single
skills: []
---

## Goal
Simulate seeded, deterministic weather conditions (clear, overcast, rain, fog banks, snow, ash) in the simulation, affecting sky, fog and lighting, and rendered via screen-space precipitation and atmospheric effects, recorded in state dumps.

## Context
- Follows WP-0026 (sun/sky), WP-0037 (terrain), and WP-0042 (water rendering).
- **Simulation**:
  - `oxel_core::weather`: `WeatherState` owned by `Sim`, seeded and stepped deterministically at 60 Hz.
  - Weather transitions follow a seeded Markov chain modulated by terrain biomes: `Clear`, `Overcast`, `Rain`, `Thunderstorm`, `Fog`, `Snow`, `Ash` (near volcanic regions, WP-0025).
  - Weather parameters: rain intensity (0.0 to 1.0), snow intensity, cloud coverage, fog density multiplier, and horizontal wind vector `(DVec3)`.
  - Weather state is included in snapshot `Environment` and in state dumps (SPEC 5.11) so replays match bit-for-bit.
- **Rendering**:
  - Decision: **Screen-space camera-frustum precipitation**.
  - Why: At 384x216 on the anchored canvas, individual 3D particle systems for rain drops and snowflakes would create massive overdraw and prone to pixel crawl. A screen-space rain/snow shader projected through the inverted camera matrix onto the anchored canvas evaluates falling streaks/flakes at texel centers, requires minimal memory, runs well within the 40 ms headless budget, and eliminates pixel crawl.
  - Atmosphere & Lighting effects: Cloud cover attenuates direct sun illuminance and increases atmospheric haze; fog banks lower fog end distance and raise base height (SPEC 7.8); rain increases surface wetness, darkening diffuse albedo and sharpening specular reflections.
  - Ash near volcanic regions: slow-falling embers and grey atmospheric tint.
- **Determinism**: Weather RNG is derived from `Sim.rng.fork("weather")`; visual noise functions for falling precipitation are seeded purely by tick and world-space ray angles.

**Re-evaluation note (2026-11-12).** The round-1 block is an ownership defect
in this WP, not evidence that `code-hard` needs escalation. The diff contains
the standalone module and its export; it does not yet connect weather to
`Sim`, snapshots, stepping, saves or the renderer. The builder log reports
three focused tests, Clippy and formatting passing, with no full Verify run.
Preserve that implementation and complete the integration before rendering.

**Orchestrator prerequisite before another builder round:** resolve overlapping
ownership, then grant the following narrow paths for the existing Goal:

- `crates/oxel-core/src/sim.rs`: own and initialize the weather process.
- `crates/oxel-core/src/game.rs`: connect fixed-tick stepping, extraction and
  automatic dumps through the shared `SimRunner` lifecycle.
- `crates/oxel-core/src/snapshot.rs`: add `Environment.weather` and its defaults.
- `crates/oxel-core/src/save.rs`: save and restore the entire process, including
  its forked RNG, countdown and in-progress transition (SPEC 5.20).
- `crates/oxel-core/src/interior.rs`: migrate its exhaustive `Environment`
  constructors and carry weather through the existing interior blend.
- `crates/oxel-tool/src/look.rs` and
  `crates/oxel-tool/examples/body_proto.rs`: migrate their exhaustive
  `Environment` literals so the workspace still builds.

These paths cannot be added under this evaluation's unowned-path exception:
open WP-0060 owns `crates/oxel-core/src/**`; WP-0057 owns `snapshot.rs` and tool
sources; WP-0063 owns `interior.rs`; WP-0024 owns `crates/oxel-tool/**`.
`wpo lint WP-0043 --json` also reports seven existing overlap warnings and no
errors. Sequence or reassign the conflicting work before granting these paths;
do not schedule another builder with the current ownership contract. This
evaluation leaves `owns` unchanged rather than granting conflicting paths.
The existing `WeatherState::dump` helper can be called from `SimRunner::dump`
in `game.rs`; `dump.rs` need not be added just to register that resource.

For the next builder, keep biome selection in the game and pass its climate
to the core process without adding a terrain dependency. `Rng::fork` takes a
numeric stream ID: the existing frozen ASCII `weather` ID implements the named
stream in this Context. Check seeded stepping, snapshot contents, real runner
dumps and mid-transition save/load continuation before adding GPU effects.
All acceptance criteria remain required; a standalone serialization test is
not evidence that the shared simulation lifecycle is connected.

**Re-evaluation note (2026-11-12).** After round 2, split the lifecycle
integration from the dependent rendering work. The previous revision identified
the correct missing paths, but no ownership change followed it: round 2 stopped
at that prerequisite without implementation changes or test reruns. Another
builder with the same contract cannot make progress. This is an orchestration
block; there is no evidence for increasing the builder tier.

The orchestrator must apply this split before dispatching more work. These are
proposed contracts, not grants made by this evaluator; the current `owns` and
all seven acceptance criteria remain unchanged. Both packages use
`builder: code-hard`, `reviewer: review`, `delegate: none`, `mode: single`.

1. **New prerequisite WP: Integrate deterministic weather into the shared
   simulation lifecycle** (orchestrator assigns its ID). Preserve the existing
   module and export. Own `crates/oxel-core/src/weather.rs`,
   `crates/oxel-core/src/lib.rs`, `crates/oxel-core/src/sim.rs`,
   `crates/oxel-core/src/game.rs`, `crates/oxel-core/src/snapshot.rs`,
   `crates/oxel-core/src/save.rs`, `crates/oxel-core/src/interior.rs`,
   `crates/oxel-core/tests/**`, `crates/oxel-tool/src/look.rs`,
   `crates/oxel-tool/examples/body_proto.rs`, `crates/oxel-render/tests/**`,
   `games/demo/src/**`, `games/demo/tests/**`, and `SPEC.md` (5.7, 5.11 and
   the persistence description in 5.20). Renderer tests belong here only for
   exhaustive `Environment` constructor migrations. Keep biome selection in
   the game, expose its climate to the core without a terrain dependency, and
   connect initialization, exactly-once fixed-tick stepping, extraction,
   automatic dumps and whole-process save/load. The exit gate is criterion 1
   through a real `SimRunner`, including repeated runs, seed isolation,
   snapshot contents and exact continuation from a save made during a
   transition. Direct serialization of `WeatherState` alone does not pass
   that gate. Run core tests and the renderer/demo checks needed by the
   constructor migrations, plus the required lint/test checks. No GPU weather
   effects belong in this prerequisite.
2. **WP-0043: Render simulated weather on the anchored canvas.** Depend on
   the merged prerequisite. Own `crates/oxel-render/**`, `games/demo/**` and
   `SPEC.md` (7.8 and consistency with the new snapshot/dump contract).
   Consume `Environment.weather`; implement and inspect wind-aligned rain,
   wet surfaces and light halos, snow flakes/scattering/cool tint, fog banks,
   cloud-driven lighting and haze, and ash/embers/grey tint. Retain this file's
   complete Goal, acceptance criteria 1–7 and Verify as the final feature
   gate, using the prerequisite's lifecycle tests for criterion 1 and fresh
   lavapipe goldens and rotation-crawl evidence for the rendering criteria.
   The feature is incomplete until both packages pass; splitting does not
   discharge any rendering requirement.

**Ownership and dispatch order for the orchestrator:** use effective WPs from
their active checkouts, not the stale statuses in this checkout. Live lint
reports WP-0024, WP-0057 and WP-0059 in progress and WP-0049 in review. Make
the prerequisite depend on their merges and WP-0042; make WP-0043 depend on
the prerequisite. Queue the currently todo WP-0058, WP-0060 and WP-0063 after
WP-0043 by adding dependency edges while retaining their existing dependencies.
This orders all seven overlap pairs reported by lint, including the broad
`oxel-core/src/**` claim in WP-0060 and the tool/interior migrations. Validate
the effective dependency graph and ownership contracts before either dispatch.
If that ordering conflicts with other active work, the orchestrator must
reassign paths before dispatch instead. This evaluator may not change those
other WPs or grant their paths. Keep this WP blocked pending the applied split;
do not treat the Context note as an executable ownership grant or automatically
retry the unchanged builder contract.

**Coordinator decision (2026-11-12 19:45).** No split. The seven integration paths the round-1 re-evaluation lists are granted to this WP (see `owns`). In this project, shared ownership between open WPs is a lint warning, not a block: each WP merges current main before integration, and conflicts are resolved there. No other WP is reordered. Work in the order the round-2 note gives: first connect weather to the shared simulation lifecycle (Sim, fixed-tick stepping, snapshot `Environment.weather`, dumps, whole-process save/load, constructor migrations) and prove criterion 1 through a real `SimRunner`, then the rendering. Keep each edit to those shared files small and local, so merges with WP-0057 (snapshot), WP-0063 (interior) and WP-0060 stay easy.

## Deliverables
- `oxel_core::weather` module with weather state machine, stepping logic, and state dump support.
- Weather integration in snapshots (`Environment.weather`).
- Screen-space rain, snow and ash precipitation rendering in `oxel-render`.
- Weather-driven lighting and height fog modulation.
- Headless golden images of rainy, snowy, and foggy scenes; state dump verification.
- SPEC 5.7, 5.11, and 7.8 updates.

## Steps
- [x] Implement `WeatherState` and deterministic transition logic in `oxel-core`.
- [x] Orchestrator: ownership granted, no split (coordinator decision above).
- [x] Integrate weather ownership, biome climate input and once-per-tick stepping in the shared simulation lifecycle; test seed and tick repeatability.
- [x] Persist the complete weather process and test exact continuation from a save during a transition.
- [x] Register weather in snapshot extraction and automatic state dumps; migrate exhaustive environment constructors and verify real runner dumps across repeated runs.
- [x] Connect weather parameters to sun illuminance, cloud cover, and height fog.
- [x] Implement and inspect screen-space rain, snow and ash; verify wind alignment, wet surfaces and halos, snow scattering and tint, and ash atmosphere.
- [x] Add weather test scenes and verify lavapipe goldens, determinism and SPEC 8.6 rotation crawl targets.
- [x] Update SPEC 5.7, 5.11 and 7.8, then complete Verify and the required `make lint` and `make test` checks.

## Acceptance criteria
1. Weather transitions predictably according to seed and tick; state dumps record weather state identically across runs.
2. Rain displays slanted falling streaks aligned with wind, darkening surfaces and casting halos around lights.
3. Snow renders falling flakes with increased ground scattering and cool atmospheric tint.
4. Fog banks dynamically reduce visibility distance according to simulated weather density.
5. Screen-space weather rendering satisfies SPEC 8.6 rotation crawl targets.
6. Headless golden tests pass on lavapipe.
7. `make lint` and `make test` pass.

## Verify
```
make lint
make test
make build
```

## Out of scope
- Dynamic puddle accumulation changing terrain colliders.
- Lightning strikes causing gameplay damage (handled by combat systems).

## Progress log
- 2026-11-12 19:28 [runner] round 1 started for builder code-hard
- 2026-11-12 19:29 [builder gpt-sol-high] Integration needs ownership of crates/oxel-core/src/sim.rs and snapshot.rs; save.rs and game.rs also need inspection for persisted weather and central stepping. Continuing standalone weather module within existing ownership.
- 2026-11-12 19:31 [builder gpt-sol-high] Implemented standalone weather module with named numeric RNG fork, climate-weighted persistent Markov transitions, five-second interpolation, horizontal wind, serializable process state and dump helper. cargo test -p oxel-core weather: 3 passed, 0 failed. Integration blocked by ownership of core simulation and snapshot files.
- 2026-11-12 19:31 [builder gpt-sol-high] Blocked: owns excludes sim.rs and snapshot.rs required for Sim.weather and Environment.weather. Extend core ownership to sim.rs, snapshot.rs, game.rs, dump.rs and save.rs to connect weather lifecycle. Standalone module and three passing tests retained; scoped clippy and formatting passed. Steps 2-5 and rendering criteria remain incomplete; verify not run.
- 2026-11-12 19:32 [runner] builder session ran on gpt-sol-high
- 2026-11-12 19:32 [runner] builder reported blocked; a re-evaluation decides whether the block is real
- 2026-11-12 19:32 [runner] re-evaluating: its builder reported itself blocked
- 2026-11-12 19:36 [runner] evaluator session ran on gpt-sol-xhigh
- 2026-11-12 19:36 [runner] re-evaluation decided revise
- 2026-11-12 19:36 [runner] round 2 started for builder code-hard
- 2026-11-12 19:37 [builder gpt-sol-high] Round 2 blocked: confirmed ownership prerequisite remains unchecked and access contract still excludes sim.rs, game.rs, snapshot.rs, save.rs, interior.rs, oxel-tool/src/look.rs and oxel-tool/examples/body_proto.rs. Resolve conflicting WP ownership and grant these seven paths before another builder round. Preserved standalone implementation; updated blocked status and handoff; no code changes, tests or Verify run.
- 2026-11-12 19:37 [runner] builder session ran on gpt-sol-high
- 2026-11-12 19:37 [runner] builder reported blocked; a re-evaluation decides whether the block is real
- 2026-11-12 19:37 [runner] re-evaluating: its builder reported itself blocked
- 2026-11-12 19:40 [evaluator gpt-sol-xhigh] Round-2 re-evaluation: ownership prerequisite was not applied; builder made no implementation changes. Marked WP-0043 blocked and proposed a lifecycle prerequisite followed by dependent rendering, preserving Goal and all seven criteria. Orchestrator action required: apply the split and explicit dependency ordering for the seven overlapping WPs, then grant the proposed paths before dispatch. No code changes or test reruns.
- 2026-11-12 19:41 [runner] evaluator session ran on gpt-sol-xhigh
- 2026-11-12 19:41 [runner] re-evaluation decided split
- 2026-11-12 19:41 [runner] re-evaluation proposes splitting the WP; the orchestrator drafts the new WPs
- 2026-11-12 20:55 [runner] round 3 started for builder code-hard
- 2026-11-12 20:58 [builder gpt-sol-high] Connected weather lifecycle and island biome input; real runner repeatability, once-per-tick snapshot and mid-transition save continuation test passed. Implementing rendering and fresh software fixtures next.
- 2026-11-12 21:01 [builder gpt-sol-high] Whole-process saves and automatic snapshots and dumps integrated; runner weather continuation passes through 7500 further ticks. Workspace all-target check and existing water golden fixture passed. Fresh weather images generated; rotation check now follows SPEC before-fog metric with an additional exact final-canvas check within anchors.
- 2026-11-12 21:03 [builder gpt-sol-high] Automatic weather snapshots and dumps verified by real runner and constructor migrations compile across all workspace targets.
- 2026-11-12 21:03 [builder gpt-sol-high] Connected cloud lighting, haze, raised fog banks, wet diffuse and specular response, snow scattering and tint, and ash atmosphere.
- 2026-11-12 21:03 [builder gpt-sol-high] Implemented and visually inspected anchored wind-aligned rain, snow and ash; material, repeatability, animation, wind and indoor isolation checks pass.
- 2026-11-12 21:03 [builder gpt-sol-high] Three weather rendering tests pass on lavapipe in 50.27s. All four goldens inspected. Before-fog rotation metrics pass combined slow and medium paths per regime; final pixels are exact within retained anchors. SPEC and README updated; running full verification next.
- 2026-11-12 21:05 [builder gpt-sol-high] WPO verify passed and set review; its configured round gate deferred make test, so ran it explicitly. First run failed only at the toy dump golden because automatic weather adds a resource. Preserved every prior value and inserted the measured weather resource into the owned core golden; rerunning workspace tests.
- 2026-11-12 21:05 [builder gpt-sol-high] Workspace rerun passed core including the updated dump golden, then found the village resident screenshot now contains seeded rain at tick 91. Inspected the new image and refreshed that owned demo golden; continuing workspace tests.
- 2026-11-12 21:07 [builder gpt-sol-high] Paused on request with a consistent tree; no workers or half-applied edits. Done: full weather lifecycle, biome climate, save continuation, snapshots and dumps, rendering, four inspected weather goldens, three passing weather rendering tests, SPEC and README. WPO verify passed lint/build/fmt/Clippy and automatically set review; left status unchanged. Half done: explicit make test passed core and demo units then was stopped at foliage integration by exact PIDs 3480367, 3480385, 3504437. Earlier runs exposed expected toy dump and rainy NPC goldens; both updated and NPC image inspected. Next: complete make test including docs, inspect further golden differences if any, then rerun verify for the final diff and close step 9. Latest test output: target/weather-workspace-test.log. Before-fog rotation passes; final-color re-anchor shimmer limitation is documented in Handoff.
- 2026-11-12 21:07 [runner] builder session ran on gpt-sol-high
- 2026-11-12 21:07 [runner] paused at the orchestrator's request after its gpt-sol-high session; round not counted; status review
- 2026-11-12 22:02 [runner] status is review; re-verifying and re-reviewing without a builder session
- 2026-11-12 22:02 [runner] check scope: whole workspace: README.md belongs to no package
- 2026-11-12 22:02 [runner] independent review: routes of gpt models are left out (the builder's)
- 2026-11-12 22:11 [runner] reviewer session ran on claude-opus-high
- 2026-11-12 22:11 [runner] review 1 requested changes: R1-F1
- 2026-11-12 22:11 [runner] round 3 started for builder code-hard
- 2026-11-12 22:12 [runner] recovery report: the runner stopped while it was writing; 30 files written, 0 deleted since 20:55; 0 of 4 Verify commands fail
- 2026-11-12 22:14 [builder gpt-sol-high] Fixed R1-F1 and proved the regression fails on the original renderer and passes after optical-depth fade; first tick mean RGB change falls from 2.316536 to 0.008309. Running weather suite and final verification next.
- 2026-11-12 22:17 [builder gpt-sol-high] Core tests including exact weather save continuation passed. Full test run exposed only npc-work golden with partially developed fog; inspected actual and expected images and refreshed this owned golden for the continuous fade. Restarting make test.
- 2026-11-12 22:18 [builder gpt-sol-high] Four weather rendering tests passed on lavapipe in 252.97s, including the new clear-boundary regression, unchanged goldens and all four rotation regimes. Workspace rerun passed updated NPC golden and reached demo integration tests. Final verify will rerun Clippy after applying its as_chunks suggestion.
- 2026-11-12 22:23 [builder gpt-sol-high] WPO verify passed make lint, release build, rustfmt check and workspace Clippy and automatically set review. Explicit make test is still running and reports headless ranged and audio failures; waiting for complete diagnostics before fixing them.
- 2026-11-12 22:26 [builder gpt-sol-high] Real seed-1 island reproduction confirms R1-F1: ticks 2880 to 2881 now differ by more than eight levels at only 1 pixel versus review baseline 6154. Inspected both screenshots; horizon pop removed. Island replay dump differs only by the automatic weather resource; refreshed owned golden without changing existing values.
- 2026-11-12 22:27 [builder gpt-sol-high] Migrated tour and island dump goldens by inserting only their measured automatic weather resource; historical palette fixture remains untouched and comparison excludes only weather. Island replay check passes. Restarted complete make test with TARGET_MAX=20 after overlapping verification swept the earlier debug binary; no further verification runs until tests finish.
- 2026-11-12 22:35 [builder gpt-sol-high] Replacement full run passed all nine headless cases in 332.09s, including audio, ranged, tour goldens, dressing, save continuation, mid-turn loading and interior/yard sky replay. Island replay also passes; completing island renders and remaining workspace checks.
- 2026-11-12 22:45 [builder gpt-sol-high] Full workspace all-target run passed every crate before oxel-render, including all demo integrations, then found only the stale world-shader source checksum in renderer units. Updated measured checksum with weather rationale; continuing all targets for renderer, terrain and tool and running all workspace docs without repeating unchanged long demo cases.
- 2026-11-12 23:03 [builder gpt-sol-high] Completed every workspace test target across the full run and its post-checksum continuation; renderer, terrain and tool all-target continuation exited 0, including weather, water, crawl and preview goldens. All workspace doc tests passed. Handoff records exact failed commands, fixes and split coverage. Running final verification for the final diff.
- 2026-11-12 23:04 [builder gpt-sol-high] Final WPO verify passed on the completed diff: make lint, make build, rustfmt check and workspace Clippy all pass; status automatically set to review. R1-F1 answered fixed, complete test-target coverage and doc tests passed as recorded in Handoff. No dependencies, version changes, commits, pushes or reviewer sessions.
- 2026-11-12 23:04 [runner] builder session ran on gpt-sol-high
- 2026-11-12 23:04 [runner] verification skipped: the builder's wpo verify passed on this tree (only the WP file changed since)
- 2026-11-12 23:04 [runner] independent review: routes of gpt models are left out (the builder's)
- 2026-11-12 23:10 [runner] reviewer session ran on claude-opus-high
- 2026-11-12 23:10 [runner] verified and review passed; done

## Re-evaluation
### After round 1 (gpt-sol-xhigh, 2026-11-12 19:36)
Revised [WP-0043](/home/grunclepug/code/.worktrees/oxel/t3-51e0c33c-5e89d430d4c92a5f/docs/plan/wp/WP-0043-weather-simulation-and-rendering.md) with required paths and smaller integration steps. The ownership blocker is genuine; conflicting WP ownership needs orchestrator resolution before another builder round. Acceptance criteria remain unchanged.

Validation: `git diff --check` passed; WPO lint reported 0 errors and 7 existing overlap warnings. Code tests were not rerun.

DECISION: revise
### After round 2 (gpt-sol-xhigh, 2026-11-12 19:41)
Documented a proposed split in [WP-0043](/home/grunclepug/code/.worktrees/oxel/t3-51e0c33c-5e89d430d4c92a5f/docs/plan/wp/WP-0043-weather-simulation-and-rendering.md): core lifecycle integration first, dependent rendering second. Kept it blocked pending orchestrator ownership and dependency changes. All acceptance criteria remain intact.

`git diff --check` passed. WPO lint: 0 errors, 7 existing overlap warnings. Tests and Verify were not rerun.

DECISION: split

## Review
### Review 1, round 2 (claude-opus-high for review, 2026-11-12 22:11)
The ledger had no open findings to rule on. I raised one new BLOCKING finding, R1-F1: I reproduced a one-tick fog pop through the real demo binary.

**What I ran, and the results:**
- `cargo test -p oxel-render --test weather -- --nocapture`: 3 passed in 96.6 s. Before-fog rotation numbers per path:
  - Rain: 0.303%/0.172% (yaw-slow) and 0.662%/0.284% (yaw-medium).
  - Snow, fog and ash are all lower.
  - Combined per regime, every result is within 1.6% crawl and 0.25% shimmer.
- `cargo test -p oxel-core --test save`: 6 passed, including `weather_runs_once_per_tick_and_resumes_mid_transition`. Both `## Try it` commands exist and do what the WP says.
- `target/release/oxel-demo --island headless` on seeds 0–3 with dumps every 300 ticks. This found a Clear→Overcast transition for seed 1 that starts at tick 2881.
- I inspected the four weather goldens and the old and new `npc-work.png`. They show what the WP claims: slanted streaks with a light halo, flakes over brighter ground, fog hiding the far pillar, and grey ash with orange embers.

**Where I found nothing:**
- **Simulation lifecycle:** clean.
  - `Rng::fork` depends only on the seed and stream, so the weather stream is independent of root draws.
  - Weather steps once per successful tick, after the game tick.
  - Snapshot extraction is overwritten consistently in `new`, `step` and `load`.
  - The dump resource sits ahead of the game's own resources.
  - The `toy-600.ron` golden only gains the weather line.
  - Saves keep the whole process, and old saves fall back to `#[serde(default)]`.
  - The demo picks climate from the biome without core depending on terrain.
- **Determinism:** no hash maps, wall-clock time or transcendental functions in simulation code. Precipitation is driven by the fixed-tick time.
- **SPEC and README:** the 5.7, 5.11, 5.20 and 7.8 additions and the README feature line match the code. README.md changes only for this feature, and Cargo.lock is unchanged.

FINDING R1-F1 BLOCKING crates/oxel-render/src/renderer.rs:1492
  Basis: Criterion 4: "Fog banks dynamically reduce visibility distance according to simulated weather density." Defect reproduced on the real code path and data: `target/release/oxel-demo --island headless --script games/demo/tests/scripts/island.input.ron --seed 1 --ticks 2883 --shots 2879,2880,2881,2882 --dumps 2880,2881 --out <dir>`.
    - The dumps show `fog_density: 1.0` at tick 2880 (Clear) and `1.0016666666666667` at tick 2881 (first tick of the transition to Overcast).
    - Pixel diffs between consecutive screenshots:
      - 2879→2880: 78 of 82944 pixels changed, 4 by more than 8 levels.
      - 2880→2881: 69221 changed, 6154 by more than 8 levels, mean absolute 1.946.
      - 2881→2882: 5577 changed, 0 by more than 8 levels, mean absolute 0.023.
    - In the shots, the sea horizon hazes over in that single tick.
  Problem: When the scene has no fog (the island's `fog: None`), any density above 1.0 inserts a fixed fog of start 5 m and end 300 m, scaled only by `/density`. A density 0.17% above clear therefore jumps visibility from unlimited to about 300 m within one tick. The reverse pop happens when a transition back to Clear finishes. Visibility does not follow density near 1.0, so the 5-second transitions pop at the start and at the end.
  Fix: Make the added fog fade continuously to zero as density approaches 1. For example, scale the inserted fog's thickness by `density - 1`, so that `3/(end-start)` is 0 at density 1, instead of a fixed 5–300 m fog.

FINDING R1-F2 NON-BLOCKING crates/oxel-render/tests/weather.rs:204
  Basis: Criterion 5 names "Screen-space weather rendering". The crawl metric reads `capture_prefog`, but composite.wgsl writes `out.prefog` before `precipitation()` runs. No test bounds the overlay's change when the canvas re-anchors. The exact final-pixel check only covers frames that keep their anchor. The builder's exploratory final-colour numbers (rain 0.18%/0.388% shimmer on slow/medium) combine to about 0.248%, just under the 0.25% ceiling.
  Problem: The criterion appears to hold, but a later change to the precipitation pattern could break the outdoor rotation shimmer target with no test failing.
  Fix: Also run `crawl` on the final canvas (`CrawlFrame.color = final_image`) and assert the combined bound. Pure rotation keeps fog fixed per world point, so that is a fair measure here.

FINDING R1-F3 NON-BLOCKING crates/oxel-render/src/renderer.rs:1491
  Basis: Performance (unmeasured; I could not isolate it in `--profile`'s aggregate stages). `sky_light` rebuilds `Atmosphere::new(haze)` whenever the haze bits change. That is about 82k transmittance samples plus a 16×16×64×20 multiple-scattering pass.
  Problem: Cloud and ash change `haze` on every tick of a 300-tick transition, so the atmosphere tables are rebuilt each tick instead of once per haze.
  Fix: Quantize the weather-driven haze into a few steps, or measure the cost of the rebuild and document it.

FINDING R1-F4 NON-BLOCKING crates/oxel-render/src/shaders/composite.wgsl:368
  Basis: Visual quality.
  Problem: `uv.x = atan2(dir.x, -dir.z) * 90` wraps at ±π. 2π·90/4 is not a whole number of cells, so the rain, snow and ash cells break in a visible seam column when the view faces +Z.
  Fix: Choose a cell width that divides 2π·90 exactly, or wrap the cell index modulo the cell count.

FINDING R1-F5 NON-BLOCKING docs/plan/wp/WP-0043-weather-simulation-and-rendering.md:151
  Basis: Accuracy of the WP record.
  Problem: Step 9 is still unchecked. The Handoff says `make test` is incomplete, but the runner reports that Verify passed.
  Fix: Check step 9 off and update the Handoff once the final Verify run is confirmed.

VERDICT: CHANGES_REQUESTED
### Review 2, round 3 (claude-opus-high for review, 2026-11-12 23:10)
RULING R1-F1 RESOLVED: I reran the review-1 reproduction on the current release binary, which was rebuilt at 23:03, after the `renderer.rs` fix at 22:45: `target/release/oxel-demo --island headless --script games/demo/tests/scripts/island.input.ron --seed 1 --ticks 2883 --shots 2879,2880,2881,2882 --dumps 2880,2881`. The dumps still show `fog_density` going from 1.0 at tick 2880 to 1.0016666666666667 at tick 2881. The pixel diffs between consecutive shots are now:
- 2879→2880: 78 changed, 4 by more than 8 levels, mean 0.0012.
- 2880→2881: 5901 changed, 1 by more than 8 levels, mean 0.0252. Review 1 measured 6154 pixels and a mean of 1.946 here.
- 2881→2882: 5741 changed, 0 by more than 8 levels, mean 0.0239.

Tick 2880→2881 now looks like any other tick. I looked at shot 2881: the horizon has no haze step. The fix at `renderer.rs:1503` sets the end distance of the added fog to `start + (end - start) / min(density - 1, 1)`. Thickness goes to zero at density 1 and joins the old 5–300 m fog divided by density at density 2. Both sides are continuous and the end distance falls monotonically. Weather returning to Clear ends at exactly density 1.0, so the transition back is just as continuous. The regression test `added_fog_fades_continuously_from_clear` passes, printing a mean of 0.008309, and it checks that the image returns exactly to clear.

**What I ran:**
- `cargo test -p oxel-core`: all targets pass. That includes `save` (6 tests, among them `weather_runs_once_per_tick_and_resumes_mid_transition`), the 83 unit tests and the toy dump golden.
- `cargo test -p oxel-render --lib static_pipeline`: passes, with the world-shader checksum re-pinned.
- `cargo test -p oxel-render --test weather -- --nocapture`: 4 passed in 143.5 s. Before-fog rotation numbers:

| Weather | Path | Crawl | Shimmer |
|---|---|---|---|
| Rain | yaw-slow | 0.30% | 0.17% |
| Rain | yaw-medium | 0.66% | 0.28% |
| Snow | yaw-slow | 0.19% | 0.08% |
| Snow | yaw-medium | 0.43% | 0.14% |
| Fog | yaw-slow | 0.17% | 0.07% |
| Fog | yaw-medium | 0.43% | 0.11% |
| Ash | yaw-slow | 0.19% | 0.08% |
| Ash | yaw-medium | 0.46% | 0.13% |

  Combined per weather, every result is within the 1.6% crawl and 0.25% shimmer targets.
- The builder's logs under `target/` match the Handoff:
  - `weather-revision-verify-final.log`: lint, build, fmt and Clippy all pass.
  - `weather-revision-workspace-final.log`: every crate passes up to the stale `static_pipeline_is_unchanged` checksum, including all 9 headless cases.
  - `weather-revision-remaining.log`: the renderer, terrain and tool targets all pass.
  - `weather-revision-doc.log`: the doc tests pass.
- I looked at the refreshed `npc-work.png`: rain streaks over the village, as the Handoff says.

**Where I found nothing new:**
- **Lifecycle, saves and dumps:** the changes since review 1 are the fog fade, the test for it, the world-shader checksum, test-only filtering of the legacy tour dump, and actual-dump output in `island.rs` when the dump differs. None of them adds a problem.
- **`Sky.daylight`:** it is documented as the interior blend share, not sun height, so scaling weather by it does not switch weather off at night.
- **Precipitation time:** it comes from `frame.sample_tick / 60`, which is fixed-tick and has no frame history.
- **Checked-in files:** Cargo.lock is unchanged, and README.md only gains the weather feature line.
- **Try it:** both commands exist and pass.
- **Step 9:** it is now checked off, which settles R1-F5.
- **Non-blocking points:** R1-F2 to R1-F4 stand as raised in review 1 and need no answer.

VERDICT: PASS

## Try it

```sh
cargo test -p oxel-core --test save weather_runs_once_per_tick_and_resumes_mid_transition
cargo test -p oxel-render --test weather -- --nocapture
```

Expect exact runner save continuation and four passing rendering tests, including
the clear-to-fog boundary regression (mean RGB change below 0.1 on its first tick). The
committed fixtures are `crates/oxel-render/tests/golden/weather-{rain,snow,fog,ash}.png`:
wind-slanted streaks and light halos, cool flakes over brightened ground,
visibility closing into fog, and grey ash with sparse orange embers. The island
demo selects climate from the biome under its camera; weather evolves naturally
every 30–120 seconds, with five-second transitions.

## Handoff

Round 3 connected the preserved weather process to Sim ownership, exactly-once
runner stepping, snapshots, automatic dumps and complete save/load. A real Bugs
runner test compares repeated runs and seeds, independently steps the expected
process, saves at tick 120 during interpolation, and compares continuation for
7500 more ticks. Existing save tests pass; all-target workspace check passes.
Old saves without weather initialize the fork from the saved seed. Island
biomes provide cold/humid/volcanic input without adding a core dependency.

The renderer consumes conditions for cloud attenuation and haze, fog distance
and height, wet diffuse/roughness and rain halos, upward-facing snow scattering
and cool fog, and ash haze/embers. Anchored texel rays and fixed-tick angular
cell noise generate precipitation without frame history. Interiors attenuate
weather by sky daylight and suppress it without a sky; underwater/viewmodel
pixels receive no overlay. Constructor migrations are local. SPEC 5.7, 5.11,
5.20 and 7.8 and the README document the contract.

Fresh lavapipe fixtures for rain, snow, fog and ash were inspected. Tests verify
fresh-renderer and repeated-frame equality, animation, wind response, material
response and no weather indoors. Rotation tests run 600 yaw-slow plus 300
yaw-medium frames per regime, checking the SPEC before-fog metric over both
paths combined and exact final weather pixels on every retained anchor.
The exploratory final-color rain metric was 0.3997% crawl / 0.1800% shimmer
on yaw-slow and 1.2126% / 0.3881% on yaw-medium; it includes fog and overlay,
whereas SPEC 8.4 defines the metric before fog. Final-color re-anchor shimmer
is not bounded by the before-fog test.

R1-F1 is answered fixed: newly supplied fog fades from zero optical depth at
clear, reaching its full layer at density 2; existing scene fog and denser
banks retain their range. The new lavapipe regression failed before the fix
(mean RGB change 2.316536) and passes after (0.008309). All four weather tests
passed in 252.97 seconds with unchanged weather goldens. The real seed-1
island reproduction at ticks 2880–2881 changes only 1 pixel by more than 8
levels, versus the review baseline of 6154. Both shots were inspected.

The partial-weather NPC golden was inspected and refreshed. Tour and island
dump goldens gain only the measured automatic weather resource; every prior
value remains pinned. The historical palette comparison excludes only that
new resource and retains its untouched historical fixture. Island replay
matches the updated headless dump. Non-blocking R1-F2–F4 remain unchanged.

WPO verify passed lint, release build, formatting and workspace Clippy. Its
round gate defers the full tests. An overlapping verification swept debug
binaries during the first full run; the replacement `make test TARGET_MAX=20`
retained them. That run passed every crate before renderer, including all
nine headless cases, island, terrain and physics, then found the stale
world-shader source checksum. Re-pinned it for the weather material changes
with the measured value and rationale. Continued all targets for renderer,
terrain and tool (excluding only the already-passed crates): exit 0, including
all weather, water, crawl and preview goldens. All workspace doc tests also
passed. The full make command was not repeated after this test-only checksum
fix; complete target coverage is recorded across
`target/weather-revision-workspace-final.log` and
`target/weather-revision-remaining.log`, with docs in
`target/weather-revision-doc.log`. Final verification follows these migrations.

No dependencies, version changes, commits, pushes or reviewer sessions.
