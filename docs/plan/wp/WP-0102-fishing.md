---
id: WP-0102
title: Fishing building blocks: cast, bite, catch window and catch table
milestone: M4
lane: skills
status: done
depends_on: [WP-0101]
builder: code-hard
reviewer: review
owns: [crates/oxel-core/src/fishing.rs, crates/oxel-core/src/water.rs, crates/oxel-core/src/lib.rs, crates/oxel-core/src/snapshot.rs, crates/oxel-core/tests/fishing*, crates/oxel-render/src/bobber.rs, crates/oxel-render/src/renderer.rs, crates/oxel-render/src/lib.rs, crates/oxel-render/tests/fishing*, games/demo/src/fishing.rs, games/demo/src/lib.rs, games/demo/data/fish*, games/demo/tests/fishing*, games/demo/tests/golden/fishing-*, SPEC.md, README.md, docs/fishing.md]
delegate: none
mode: single
skills: []
---

## Goal
A game can let a character cast a line into water, wait for a seeded bite, react within a catch window, and land a catch from a table the game supplies, with the bobber shown by the renderer. The minigame's feel and the fish stay in the game.

## Context
- Follows WP-0101 in the same lane. SPEC 5.17 (water bodies: `Water::at` gives the body and surface at a point), 5.18 (items; `ItemLog`), 5.7 (snapshots: what the renderer draws comes from the snapshot), 4 (saves, dumps, seeded RNG).
- **Casting:** a `FishingLine` component: cast from the character toward a target point; the line lands where the target meets a water surface, or fails cleanly if there's no water within the cast range. `Water::at` returns surface, depth and current but no body identity, and `None` at or above the surface: define a cast query (for example, a downward probe from above the target that finds the surface below), and a stable body identity the game supplies with its water bodies, extending `water.rs` as needed. State: casting, waiting, bite, reeling, done, with the bobber's position.
- **Bite and window:** a seeded bite timer per cast (from a seed the game passes, the water body and a per-body or per-kind rate the game supplies), then a catch window in ticks during which the game's input must react; react in the window and the catch is drawn from a runtime catch table the game supplies (item IDs and weights, validated when constructed: no zero total, no unknown items); react early or late and it's lost. Everything deterministic from the seed and the inputs.
- **Timing pinned:** casting and reeling take fixed game-set tick counts; the catch window is [bite tick, bite tick + window) in ticks; moving more than a game-set distance or cancelling ends the cast with no catch. Each is tested.
- **The catch** goes into the inventory through `ItemLog::pick_up`, with the same no-room handling as WP-0101.
- **Renderer:** the bobber's position and state go in the snapshot; the renderer draws a bobber (and a simple line) from them. Rendering never feeds back.
- **Saves and dumps:** a save at any state continues identically.
- **Demo:** cast into the village pool or the sea in a scenario (its own script, pins and a golden of the bobber).
- SPEC wording: decide with Sol at the time, under the owner's standing instruction.

## Deliverables
- The fishing component and its states, seeded bite and catch window, catch tables, snapshot and renderer bobber, saves and dumps, the demo scenario, SPEC text.

## Steps
- [x] Cast onto water, states, bobber in the snapshot.
- [x] Seeded bite, catch window, catch table, inventory.
- [x] Renderer bobber; saves and dumps; demo scenario; SPEC.

## Acceptance criteria
1. Tests: a cast onto water lands on its surface; onto dry ground or out of range it fails cleanly; the bite tick is the same for the same seed and inputs; reacting inside the window catches from the table, outside it loses the fish; a full inventory follows the defined rule.
2. Saves in each state continue identically (dumps equal).
3. A golden shows the bobber on water, inspected; existing scenarios, goldens and dumps are unchanged. `make lint` and `make test` pass.

## Verify
```
make lint
make test
```

## Out of scope
- The minigame's feel, fish behaviour, rods or bait progression (the game's).

## Progress log
- 2026-11-15 01:22 [runner] round 1 started for builder code-hard
- 2026-11-15 01:26 [builder gpt-sol-high] Implemented water surface probe, saved fishing state machine and snapshot geometry; testing timing boundaries and building demo evidence next
- 2026-11-15 01:28 [builder gpt-sol-high] Core fishing tests pass: 4 tests cover surface and range, half-open window, delivery, cancellation and save continuation in every phase; demo fixture and renderer are implemented, building captures next
- 2026-11-15 01:30 [builder gpt-sol-high] Implemented and inspected sea-jetty bobber golden and pinned two seeded catches including full-pack remainder; six core tests pass; release build running before final verification
- 2026-11-15 01:31 [builder gpt-sol-high] Release build passed in 1m 21s; final save-continuation test now compares complete fishing inventory event and drop dumps after resuming every phase; starting required verification
- 2026-11-15 01:33 [builder gpt-sol-high] WPO verify passed and set review; configuration defers make test to workspace verification, running make test explicitly now to confirm the full acceptance criterion
- 2026-11-15 01:39 [builder gpt-sol-high] Full make test terminated with exit 143 during long headless integration tests; no assertion failures reported; focused fishing tests and WPO lint verification passed. Running remaining renderer physics navigation terrain tool tests separately.
- 2026-11-15 01:51 [builder gpt-sol-high] Follow-up renderer physics navigation terrain and tool all-target tests passed, including unchanged goldens and CLI stability checks; workspace doc tests passed. Full make test remains unconfirmed after exit 143 in demo headless tests; recorded exact limitation in handoff.
- 2026-11-15 01:52 [runner] builder session ran on gpt-sol-high
- 2026-11-15 01:52 [runner] verification skipped: the builder's wpo verify passed on this tree (only the WP file changed since)
- 2026-11-15 01:52 [runner] independent review: routes of gpt models are left out (the builder's)
- 2026-11-15 02:18 [runner] reviewer session ran on claude-opus-high
- 2026-11-15 02:18 [runner] review 1 requested changes: R1-F1
- 2026-11-15 02:18 [runner] round 2 started for builder code-hard
- 2026-11-15 02:19 [builder gpt-sol-high] Round 2 fixes Bite save coverage and related cancellation movement coverage with explicit phase assertions; all six core fishing tests pass; starting WPO verification
- 2026-11-15 02:20 [builder gpt-sol-high] Round 2 WPO verify passed and set review; six focused fishing tests passed; only test coverage and handoff changed in this round
- 2026-11-15 02:20 [runner] builder session ran on gpt-sol-high
- 2026-11-15 02:20 [runner] verification skipped: the builder's wpo verify passed on this tree (only the WP file changed since)
- 2026-11-15 02:20 [runner] independent review: routes of gpt models are left out (the builder's)
- 2026-11-15 02:22 [runner] reviewer session ran on claude-opus-high
- 2026-11-15 02:22 [runner] verified and review passed; done

## Review
### Review 1, round 1 (claude-opus-high for review, 2026-11-15 02:18)
The review asks for one change. `make test` passed in full (exit 0), but the tests never save or cancel a line while it's in the Bite phase, which acceptance criterion 2 requires.

**What I checked:**
- **Full test run:** `make test` passed with exit 0, so the earlier exit 143 doesn't reproduce. There are 89 `test result: ok` lines and no failures.
- **Fishing tests:** in core `tests/fishing.rs`, 6 passed. In demo `tests/fishing.rs`, 2 passed and 1 is ignored (`record_fishing_pins`). That matches the "Try it" section, and both of its commands exist.
- **Reference files:** after the run, `git status` shows the same 19 entries as before, so no existing golden or dump changed.
- **Golden image:** I looked at `games/demo/tests/golden/fishing-bobber.png`. It shows a red bobber on the green-blue water beside the jetty, with a dotted pale line back to the jetty end.
- **No problems found in:**
  - the `FishingLine::tick` timing logic and the half-open window;
  - the cast probe and range check;
  - the catch table's validation and weighted draw;
  - delivery that leaves everything unchanged on error;
  - the renderer's added models (the bobber and line use one level of detail, so they share no per-key state with the character);
  - the README line;
  - the claims in SPEC and `docs/fishing.md`, checked against the code.

The ledger had no open findings, so there are no rulings.

FINDING R1-F1 BLOCKING crates/oxel-core/tests/fishing.rs:238
  Basis: Acceptance criterion 2, "Saves in each state continue identically (dumps equal)."
  Problem: `each_phase_saves_through_registry_and_continues_with_identical_dumps` saves at t in [0, 2, 5, 6, 8], with the reaction at tick 5, which is the bite tick (`line()` has casting 2 + wait 3, so `bite_tick() == 5`). At t=5 the reaction moves the line straight from Waiting to Reeling. The saved phases are therefore Casting, Waiting, Reeling, Reeling and Done; Bite is never saved. The demo script saves only once, in Waiting (`fishing-script.dump`, third dump, `phase: Waiting`). No test saves and resumes a line in the Bite phase, so the handoff's claim of "save/restore in every phase" is not true.
  Fix: add a case that saves after tick 5 without reacting (for example, react at 6, so tick 5 leaves the line in Bite). Assert `Phase::Bite` before saving, then continue and compare dumps.

FINDING R1-F2 NON-BLOCKING crates/oxel-core/tests/fishing.rs:153
  Basis: The WP Context says "moving more than a game-set distance or cancelling ends the cast with no catch. Each is tested." The test is named `..._end_every_active_phase`.
  Problem: it uses t in [0, 2, 5, 6] with the reaction at 5. For the same reason as R1-F1, a line in the Bite phase is never cancelled or moved too far. Also, no test asserts that the line is still Casting at tick 1 when `casting` is 2. Only Waiting at tick 2 is checked.
  Fix: include a Bite-phase case (tick to 5 without reacting), and assert `Phase::Casting` after one tick.

FINDING R1-F3 NON-BLOCKING SPEC.md:246
  Basis: SPEC 5.7 lists the `Snapshot` fields as the contract between simulation and renderer. A later WP added `water` to that list.
  Problem: `Snapshot::bobbers` (crates/oxel-core/src/snapshot.rs:463) is missing from the 5.7 struct listing. The rule in 5.7 that the renderer "interpolates matching keys" also doesn't mention that bobbers are drawn from the current snapshot only, without interpolation.
  Fix: add `pub bobbers: Vec<Bobber>, // active fishing lines (5.17), current tick only, not interpolated` to the 5.7 listing.

FINDING R1-F4 NON-BLOCKING crates/oxel-core/src/fishing.rs:10
  Basis: API clarity. `oxel_asset::BodyId(u32)` already names a skinned body, and `Skinned::body` uses it in snapshots.
  Problem: `oxel_core::fishing::BodyId(u64)` is a second public `BodyId` with a different meaning (a water body). A game that imports both `oxel_core::fishing::*` and the asset `BodyId` gets a name clash, and readers of the code can mix them up.
  Fix: rename it to `WaterBodyId` (or `WaterId`).

FINDING R1-F5 NON-BLOCKING crates/oxel-core/src/fishing.rs:53
  Basis: Rust guidelines: "A panic means a bug, never bad input."
  Problem: `CatchTable`, `Timing` and `FishingLine` derive `Deserialize` and skip the checks their constructors run. A loaded save with `total: 0` panics in `Rng::below(0)`. A save in Reeling with `caught: None` panics at `expect("reeling has a selected catch")`. Saves are written by the engine, so this is unlikely.
  Fix: deserialize `CatchTable` through `#[serde(try_from = ...)]` so it is re-validated, or document that saves are trusted.

FINDING R1-F6 NON-BLOCKING games/demo/src/fishing.rs:121
  Basis: Readable dumps. The gathering demo builds its dumps from a real `Sim`.
  Problem: every fishing demo dump is built from a fresh `Sim::new(101)`. Every header therefore says `tick: 0` while the scenario's own tick goes up to 29. The demo's SaveLoad step is also a RON round trip of `State`, not `save::write`/`save::restore`; the core test does cover that real save path.
  Fix: set the dump's sim tick from `self.tick`, or drop the misleading header.

FINDING R1-F7 NON-BLOCKING crates/oxel-render/src/bobber.rs:13
  Basis: SPEC 8, pixel stability.
  Problem: the line is a 2 mm cuboid, much thinner than a pixel at 384x216, so it rasterizes as a dotted line (visible in the golden). It is likely to flicker as the camera moves. The bobber also jumps once per tick while casting and reeling, because it isn't interpolated.
  Fix: size the line's thickness to about a pixel at its distance, or draw it as a line. Interpolate the bobber between `prev.bobbers` and `curr.bobbers`.

ORCHESTRATOR: the Context asks the demo to "cast into the village pool or the sea". The demo uses its own flat sea and a two-cuboid jetty, not the demo world's sea or pool. That follows the gathering scenario's isolated-fixture precedent and acceptance criterion 3 accepts it, but if the owner wanted the real world location, a follow-up WP should move the scenario there.

VERDICT: CHANGES_REQUESTED
### Review 2, round 2 (claude-opus-high for review, 2026-11-15 02:22)
RULING R1-F1 RESOLVED: `each_phase_saves_through_registry_and_continues_with_identical_dumps` (crates/oxel-core/tests/fishing.rs:246) now saves at t in [0, 2, 5, 6, 8] with the reaction at tick 6, and checks the phase before each save. I traced `FishingLine::tick` with `line()` (casting 2, bite 5, window 2). After 5 ticks with no reaction the line is in `Phase::Bite` (elapsed 5 ≥ bite 5, and 5 < 7). The reaction at 6 starts Reeling with `reel_end` 8, and delivery at 8 leaves it Done. So the saved phases are now Casting, Waiting, Bite, Reeling and Done. In each case the save goes through `save::write`/`save::restore`, `assert_eq!(l, restored)` holds, and the dumps match before and after continuing to tick 12. `cargo test -p oxel-core --test fishing` ran 6 tests: 6 passed, 0 failed.

What I checked this round:
- **The open finding (R1-F1):** I traced the timing by hand against `FishingLine::tick`, and the Bite case is genuinely saved and resumed, as described above.
- **The related R1-F2 gaps:** both are closed.
  - `movement_and_cancellation_end_every_active_phase` (tests/fishing.rs:155) now includes `(5, Phase::Bite)` and asserts the phase before it cancels or moves the line.
  - `surface_range_identity_and_table_validation` now asserts `Phase::Casting` after the first tick.
- **Demo tests:** `cargo test -p oxel-demo --test fishing` ran 2 passed and 1 ignored (`record_fishing_pins`), which is what "Try it" says. Both of its commands exist and pass.
- **Lint:** `cargo clippy -p oxel-core --all-targets --locked -- -D warnings` is clean.
- **Files:** `git status` shows the same 19 paths as in review 1, all inside the WP's owns. README.md has only the one Fishing feature line. Cargo.lock has no changes.
- **Runtime code:** it matches what review 1 checked. Round 2 changed only the tests and the handoff, so I found nothing new in `fishing.rs`, `water.rs`, `bobber.rs`, the renderer hook, SPEC or `docs/fishing.md`.

No new findings. The NON-BLOCKING findings R1-F3 to R1-F7 and the ORCHESTRATOR note from review 1 still stand as written, and none of them blocks.

VERDICT: PASS

## Try it

```sh
cargo test -p oxel-core --test fishing
cargo test -p oxel-demo --test fishing
```

Expect six core tests and two demo tests to pass (one demo recording helper is
ignored). Inspect `games/demo/tests/golden/fishing-bobber.png`: a red bobber floats
on the sea beside the jetty with a pale line back to the character. The pinned
script catches twice and retains the second fish in `drops` when the pack is full.

## Handoff

Round 2 fixes R1-F1 and the related R1-F2 coverage gap. The save-continuation
and cancellation/movement cases now react at tick 6 and assert each expected
phase before exercising it, including Bite at tick 5. The surface test also
asserts Casting after tick 1. All six core fishing tests pass. No runtime,
rendering, golden or dump inputs changed, so existing capture evidence stands.
The independent round-1 review completed `make test` with exit 0 (89 passing
test-result lines), resolving the interrupted builder run described below.
Round-2 WPO verification passed: make lint, formatting check and scoped Clippy;
WPO set status to review. As in round 1, make test is deferred to workspace
verification; this round ran the six affected core tests directly.

Implemented cast-local timing, RNG and weighted catch selection with game-owned
stable body identities. The water surface probe works independently of submerged
`Water::at` queries. Delivery uses ItemLog and returns leftovers once. Saves retain
phase, elapsed time, table, tuning and selected catch. Snapshot bobbers render as
ordinary opaque geometry using private appended models; empty snapshots append
no geometry. Existing golden and dump files were not edited.

Six focused core tests pass, covering timing boundaries, surface/range validation,
weighted selection, stream independence, movement/cancellation, full packs,
atomic delivery errors and save/restore in every phase. Demo dump pins cover
two seeded casts and a full-pack remainder. The software-rendered sea bobber
golden was generated and visually inspected: surface placement and line visible.
The demo remains an isolated scripted fixture, following the gathering scenario;
it adds no fishing keybinding to the interactive game.

Validation: `make build` passed (release, 1m 21s). WPO `verify` passed,
including `make lint`, formatting and scoped Clippy, and set status to review.
The configuration defers `make test` to workspace verification, so it was also
run explicitly. That run terminated with exit 143 during the long headless
integration tests; no assertion failures were reported before termination.
All six core fishing tests and both demo fishing tests passed in that run,
along with the existing forest, building and grounding goldens and dump pins.
The complete `make test` acceptance criterion remains unconfirmed. A separate
`cargo test --workspace --doc` run passed.

Follow-up `cargo test -p oxel-render -p oxel-physics -p oxel-nav -p oxel-terrain
-p oxel-tool --all-targets` passed, including all existing renderer goldens,
water/weather rotation stability, terrain water ordering, CLI crawl checks and
tool preview goldens. No existing reference files were changed. Remaining full
suite uncertainty is the interrupted demo headless run and demo test binaries
after it; the workspace gate should complete those before merge.
