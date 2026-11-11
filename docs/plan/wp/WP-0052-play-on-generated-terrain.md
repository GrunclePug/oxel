---
id: WP-0052
title: Play on generated terrain in a window and headless
milestone: M3
lane: world
status: done
depends_on: [WP-0040]
builder: code-hard
reviewer: review
owns: [crates/oxel-app/**, crates/oxel-render/src/terrain.rs, crates/oxel-render/src/renderer.rs, crates/oxel-render/src/lib.rs, games/demo/**, SPEC.md, docs/terrain.md, README.md, Makefile]
delegate: none
mode: single
skills: []
---

## Goal
A game can be played on a generated world: the simulation streams terrain chunks with collision and water, and the windowed client and the headless runner both draw that same world through the renderer's terrain path, with patches built off the render thread. The demo gets a playable island to prove it.

## Context
- The pieces exist, but no game uses them together:
  - `oxel_terrain::TerrainSource` (WP-0030, `crates/oxel-terrain/src/stream.rs`) is a `ChunkSource` over a generated `World`, with `required_around` and per-chunk water.
  - `oxel_app::WorldField` and `Renderer::set_terrain` (WP-0037) draw a `World` to the horizon.
  - WP-0040 builds terrain patches on worker threads.
  - WP-0026 provides the sun, sky and time of day.
- But no windowed path calls `Renderer::set_terrain` (WP-0040 review 2), and the demo's terrain is a fixed set of shots (`games/demo/src/walk.rs`). `oxel_app::Client` has no way to give the renderer a game's world.
- Add a generic way for a game to declare its terrain to the runner, so the windowed client and the headless runner both call `set_terrain` once the world is ready. Keep the simulation's world and the renderer's world the same `Arc<World>`; don't generate it twice. For example, an optional terrain hook on `Client` or `Game` that returns the world, or the runner reading it from the game's `TerrainSource`. Choose, say why in the Handoff, and update SPEC 5.19 and 7.11.
- Generation of a 16 km world takes several seconds. In a window, show the sky (or a plain loading frame) until the world is ready, without blocking the event loop. Headless, wait for it. The global grid cache (`World::load_or_generate`) goes under `$XDG_CACHE_HOME/<game>/terrain`.
- The demo: add a playable mode on its island (`crates/oxel-terrain/recipes/small.ron`), for example `oxel-demo play --island`. She walks, swims and climbs the slopes it allows, and the clock moves the sun. Keep the gallery as the default and every existing golden unchanged.
- WP-0040 added `make flight` but couldn't list it in the README (outside its owns). Add it to the README's Development list: `make flight   # terrain flight benchmark, both patch-building modes, GPU and lavapipe (docs/performance.md)`.
- barrow (a game in another repository) is waiting on exactly this to put its own land on screen. Keep the API generic and document it in `docs/terrain.md` with a minimal example.

- **Orchestrator, after the merge into master conflicted (2026-11-10 18:24).** master now holds WP-0045 (saves in windowed play: `SaveManager`, `Autosave`, `Client.autosave_minutes`, `RenderState` in `window.rs`, a step function returning `(bool, action)`) and WP-0044 (UI). Merge master into this branch and resolve by keeping both features:
  - `oxel-app/src/lib.rs`: keep both `terrain` and `autosave_minutes`.
  - `window.rs`: your boot path creates the session after the world is ready, while master sets up saves and autosave from `app.session` before `run_app`, and calls `app.finish_write()` after it. Move the save setup to where the session exists, and keep `finish_write` and your `(result, session)` return.
  - The step function: both sides changed its return type. Combine them.
  - `games/demo/src/main.rs` and your `client::island()`/`client::gallery()`: add `autosave_minutes`. A dedicated save directory per mode is fine.
  - Every existing golden, the island goldens and saves in windowed play must all work. The full `make test` must pass on the merged branch.

## Deliverables
- The terrain hook in `oxel-app`, the loading behaviour, the demo's island mode with a scripted walkthrough (dump and screenshot goldens), and the SPEC and docs updates.

## Steps
- [x] Design the hook; wire the windowed client and the headless runner.
- [x] Add the demo's island mode, with a scripted walk across a slope, into water and out.
- [x] Goldens, docs, SPEC.

## Acceptance criteria
1. A headless scripted walk on the demo's island replays to identical dumps and shots across runs. The shots show streamed terrain drawn by the terrain renderer under the sun, with her shadow. Describe them in the Handoff.
2. The same script, run in a window by `replay`, reaches the same final dump (SPEC's windowed-replay rule). The window keeps handling events while the world generates (show how, in a test or measured).
3. The simulation and the renderer share one `Arc<World>`, shown in a test or by code reference in the Handoff.
4. `docs/terrain.md` has a minimal example for a game. Every existing golden passes, and `make lint` and `make test` pass.

## Verify
```
cargo test -p oxel-app
cargo test -p oxel-demo
```

## Out of scope
- Foliage, waves and weather (WP-0041 to WP-0043), and towns.

## Progress log
- 2026-11-10 17:35 [runner] round 1 started for builder code-hard
- 2026-11-10 17:43 [builder claude-opus-medium] Step 1: Client::terrain hook (TerrainFn, TerrainEnv with XDG cache dir), Boot builds terrain on its own thread with a loading frame in the window, headless waits; oxel-app tests pass. Next: demo island game.
- 2026-11-10 17:44 [builder claude-opus-medium] Island game games/demo/src/island.rs and client::island plus main --island written and compiling; not yet run or tested. Next: script, island tests, goldens, docs, SPEC, README.
- 2026-11-10 17:45 [runner] builder session ran on claude-opus-medium
- 2026-11-10 17:45 [runner] builder session handed off (your context reached 182,088 tokens (the handoff point is 180,000)); round not counted; a fresh session continues from its handoff
- 2026-11-10 17:45 [runner] round 1 started for builder code-hard
- 2026-11-10 17:52 [builder claude-opus-medium] Step 2: island walk script, tests/island.rs (two headless runs with XDG cache, goldens island-*.png and island-1200.ron, replay session with uneven frames reaches the golden dump), tests/island_world.rs (one Arc World shared, strong counts). Next: docs, SPEC, README.
- 2026-11-10 18:09 [builder claude-opus-medium] Step 3: SPEC 5.10 5.19 7.11, docs/terrain.md game example, README island usage and make flight; make lint clean, make test passes. Running wpo verify.
- 2026-11-10 18:20 [runner] builder session ran on claude-opus-medium
- 2026-11-10 18:20 [runner] verification skipped: the builder's wpo verify passed on this tree (only the WP file changed since)
- 2026-11-10 18:24 [runner] reviewer session ran on claude-opus-high
- 2026-11-10 18:24 [runner] verified and review passed; done
- 2026-11-10 18:24 [runner] round 1 started for builder code-hard
- 2026-11-10 18:25 [runner] builder session ran on claude-opus-medium
- 2026-11-10 18:25 [runner] builder session ended short of review (status in_progress); round not counted; its session is continued
- 2026-11-10 18:25 [runner] round 1 started for builder code-hard
- 2026-11-10 18:25 [runner] continuing builder session adc3d8e1-3279-4ac5-bbbb-be56bedddc20 on claude-opus-medium (42,692 tokens of context)
- 2026-11-10 18:46 [builder claude-opus-medium] Merged master (WP-0044, WP-0045) with approved no-commit merge, resolved lib.rs, window.rs (saves set up once the session exists), demo main and clients; loading-frame wording fixed; make lint clean, make test passes
- 2026-11-10 18:59 [runner] builder session ran on claude-opus-medium
- 2026-11-10 18:59 [runner] builder session ended short of review (status in_progress); round not counted; its session is continued
- 2026-11-10 18:59 [runner] round 1 started for builder code-hard
- 2026-11-10 18:59 [runner] continuing builder session adc3d8e1-3279-4ac5-bbbb-be56bedddc20 on claude-opus-medium (80,798 tokens of context)
- 2026-11-10 19:15 [builder claude-opus-medium] Second merge of master (WP-0053 client defaults) resolved: terrain option via Client::new default and .terrain setter, demo clients on the builder, SPEC 5.10 and docs example updated; make lint clean, make test passes
- 2026-11-10 19:26 [runner] builder session ran on claude-opus-medium
- 2026-11-10 19:26 [runner] verification skipped: the builder's wpo verify passed on this tree (only the WP file changed since)
- 2026-11-10 19:30 [runner] reviewer session ran on claude-opus-high
- 2026-11-10 19:30 [runner] verified and review passed; done

## Review
### Review 1, round 1 (claude-opus-high for review, 2026-11-10 18:24)
I found no blocking problem. I checked every acceptance criterion and each Try-it command, and they hold up. One documentation claim is wrong (the loading frame is not the sky). Two smaller points are optional.

**What I ran**
- `make build` succeeded.
- `make lint` is clean.
- `cargo check -p oxel-demo --no-default-features --lib` builds: the simulation library with `island.rs` compiles without the client.
- The Try-it headless command, `target/release/oxel-demo headless --island --adapter software --script games/demo/tests/scripts/island.input.ron --shots 240,780,1200 --dumps 1200 --out target/review-island`, exited 0.
  - Its `state-001200.ron` is byte-identical to `games/demo/tests/golden/island-1200.ron`. So the release build, which generated the island fresh into the real cache, matches the debug-built golden.
  - Its shot at 780 matches the golden visually.
- I looked at the goldens `island-0240`, `island-0780` and `island-1200`. They match the Handoff's descriptions:
  - streamed terrain drawn by the terrain renderer;
  - sunlit sand, rock and grass slopes;
  - the water surface;
  - her shadow on the sand (240) and on the water (780).

**Where I found nothing**
- **Headless shots don't change between runs:** headless opens its GPU with `Gpu::new`, which isn't a window. So `terrain_sync` defaults to synchronous (`renderer.rs:1157`) and every frame waits for its patches, as SPEC 7.11 now says.
- **Windowed boot:**
  - **Errors:** a failing hook, a panicking hook and a window closed before the start all end the run with the right result; `--dump` gives an error when nothing ran.
  - **Input before the start:** game input is dropped until the session exists.
  - **The loading label:** it doesn't stay on screen, because `redraw` replaces the UI list every frame (`window.rs:326`).
- **Gallery path:** `Boot::new(None, ..)` starts the session at once, as before.
- **Determinism:** generation doesn't depend on the thread count (`oxel-terrain/src/par.rs:2`). `start()` uses `sqrt`, `libm::atan2` and tie-broken min/max. The cache is written to a temporary file and renamed into place (`cache.rs:129`), so a run killed mid-generation leaves no half-written file.
- **One shared world:** `island_world.rs` and the code path the Handoff cites both hold.
- **`docs/terrain.md` example:** every name it uses exists: `oxel_app::Terrain`, `TERRAIN_SURFACES`, `World::try_generate`, `TerrainSource::new(Arc)`, and the "Streaming" section it refers to.
- **README:** the changes are limited to the island usage and the `make flight` line.
- **Cargo.lock:** unchanged.
- **Existing goldens:** none modified.

FINDING R1-F1 NON-BLOCKING crates/oxel-app/src/window.rs:383
  Basis: The changed docs say something the code doesn't do: SPEC 5.19 ("draws a loading frame (the sky and a label)"), docs/terrain.md:133 ("draws the sky with 'Generating the world...'"), the Handoff ("an empty snapshot, i.e. the sky") and the Try it note ("A window opens on the sky"). The WP allows a plain loading frame, so the behaviour itself is acceptable.
  Problem: `View::loading` renders `Snapshot::default()`, whose `Environment::default()` has `sky: None` (`oxel-core/src/snapshot.rs:390`). `update_sky` then returns `None` (`renderer.rs:1182`), so the composite's `open` flag is false and empty pixels get no `open_sky` (`composite.wgsl:375-377`). The result is the cleared, unlit background (black) plus the label. Anyone following the Try it would see a dark frame, not the sky.
  Fix: Reword SPEC 5.19, docs/terrain.md and the Handoff to "a plain frame with a label". Or, if the sky is wanted, give the loading snapshot a fixed `Sky`.

FINDING R1-F2 NON-BLOCKING games/demo/src/main.rs:11
  Basis: It makes the island mode hard to discover. Every other mode and flag shows in `--help`.
  Problem: `--island` is removed from the arguments before clap sees them, so `oxel-demo --help` and `oxel-demo play --help` never mention it. Only the README and the WP name it.
  Fix: Mention `--island` in the binary's `about`/`after_help` text through `Cli::command()`, or document it in the `main.rs` doc comment and SPEC 5.10's demo notes.

FINDING R1-F3 NON-BLOCKING games/demo/tests/island.rs:131
  Basis: Gap in the evidence for criterion 2 ("The same script, run in a window by `replay`, reaches the same final dump"). The evidence is acceptable, but it skips the windowed code path.
  Problem: The criterion is shown by driving `Session::<Island>::replay` with uneven frame times. The event-loop half is shown by `Boot::poll` in `boot.rs:264`. Neither runs `window::run` or the `Poll::Started` branch (`window.rs:267`) where `set_terrain` is called and the frame clock resets. That branch only touches render state and `view.last`, so the dump can't differ, but nothing tests it.
  Fix: Optional: a short manual `replay --island ... --dump` run on a nested or offscreen display, with its result recorded in the Handoff.

VERDICT: PASS
### Review 2, round 1 (claude-opus-high for review, 2026-11-10 19:30)
No blocking problems on the merged tree; WP-0052 passes review 2. The ledger had no open findings, so there are no rulings to make. Review 1's R1-F1 is fixed: SPEC 5.19, `docs/terrain.md`, the Handoff and the Try it section now all say "a plain frame". I did not raise R1-F2 or R1-F3 again.

**What I ran**
- **Build and lint:** `make build` succeeded and `make lint` is clean.
- **Try it, headless:** `target/release/oxel-demo headless --island --adapter software --script games/demo/tests/scripts/island.input.ron --shots 240,780,1200 --dumps 1200 --out target/review2-island` exited 0. Its `state-001200.ron` is byte-identical to `games/demo/tests/golden/island-1200.ron`, so the second merge left the island run unchanged.
- **Tests:**
  - `cargo test -p oxel-app` passed: 49 unit tests (the three `boot::tests` among them) and the 2 tests in `tests/client.rs`.
  - `cargo test -p oxel-demo --test island_world` passed: one shared `Arc<World>`, and `generations() == 1`.
- **Scope against master:** `git diff master --stat` lists only paths the WP owns, plus the WP file. `Cargo.lock` and `Cargo.toml` have no changes against master; their diff against the branch point is only master's version bump to 0.54.0. The `README.md` changes are limited to the island usage and the `make flight` line.

**Where I found nothing**
- **Second merge (client defaults):**
  - `Client::new` sets `terrain: None`, with a `#[must_use]` `.terrain()` setter. The doc comment and SPEC 5.10 both list "no terrain" among the defaults.
  - `client::gallery()` builds the same client `main.rs` built before: name, version, assets, bindings, sounds, look and UI, with the default autosave.
  - `client::island()` builds on the same `base()` and adds the look, the terrain hook and `autosave_minutes(0)`.
- **Conflict markers:** none in SPEC, the `oxel-app` sources, the demo sources, the README or `docs/terrain.md`.
- **Window and boot paths:**
  - `start_saves` runs only in live play, once a session exists, and only once.
  - Until the session starts, game input, mouse motion and `release_all` are skipped.
  - `Poll::Started` resets `view.last`.
  - A hook that fails, or a window closed early, ends the run with `(result, None)`, and `play` and `replay` handle both. A dump requested when nothing ran is an error.
  - `finish_write` still runs after the event loop.
- **Headless:** the hook runs before `--load` and before the runner, and `set_terrain` comes before tick 0.
- **`docs/terrain.md` example:** `Terrain { field, materials, view_distance }`, `TerrainEnv { cache, threads }`, the `.terrain()` setter and `oxel_app::Terrain` all match the code.
- **Determinism:** `start()` uses only `sqrt`, which is exactly rounded, and `libm::atan2`, with ties broken by index. The world is generated once per process, through a `OnceLock`. A world loaded from the cache gives the same golden as a freshly generated one: the replay test generates without a cache and still matches it.

FINDING R2-F1 NON-BLOCKING crates/oxel-app/src/window.rs:268
  Basis: Island play turns on save keys and a save menu for a game that can't save. It also shares the gallery's save directory, though the orchestrator offered "A dedicated save directory per mode is fine". I traced this in the code; I did not run it in a window.
  Problem: `Island` leaves `Game::SAVES` at `None`, and `client::island()` only sets `autosave_minutes(0)`. `start_saves` still creates a `SaveManager` in `saves::save_dir("oxel-demo")`, the gallery's directory. In `play --island`:
  - F5 calls `Session::save`, which returns `SaveError::Unsupported`, so the player sees "save failed".
  - F6 lists the gallery's saves.
  - F9, or loading from the menu, fails in `Session::load` with `Unsupported`.

  The failures are handled, but these controls are on screen and can never work.
  Fix: In `start_saves`, return early when `G::SAVES.is_none()`.

ORCHESTRATOR: The second merge's index still marks `SPEC.md`, `crates/oxel-app/src/lib.rs` and `games/demo/src/main.rs` as unmerged (`UU` in `git status`). The working-tree files are resolved and have no conflict markers, so wpo needs to stage them (`git add`) before it commits the merge.

VERDICT: PASS

## Try it
```
make build
target/release/oxel-demo play --island
# A window opens on a plain dark frame with "Generating the world..." for a second or two
# (the first run caches the island under ~/.cache/oxel-demo/terrain; later runs
# load it), then she stands on a beach facing the sea. Walk (WASD), sprint
# (Shift) into the water: she wades, then swims; turn back and climb out up
# the beach. V switches camera; H hastens the clock and the sun moves.
target/release/oxel-demo headless --island --adapter software \
  --script games/demo/tests/scripts/island.input.ron --shots 240,780,1200 --dumps 1200 --out out/island
target/release/oxel-demo replay --island games/demo/tests/scripts/island.input.ron --dump out/island/window.ron
# out/island/window.ron equals out/island/state-001200.ron.
target/release/oxel-demo play
# Without --island the gallery runs as before, with saves: F5 saves, F9 loads,
# F6 opens the save menu.
```

## Handoff
**Design.** The hook is `Client::terrain: Option<TerrainFn>`, `TerrainFn = fn(&TerrainEnv) -> anyhow::Result<Terrain>` (`crates/oxel-app/src/terrain.rs`). It sits on `Client` rather than `Game` because it returns the renderer's `Terrain`, which the simulation crates (`oxel-core`, a game's sim library) must not depend on; it is generic over any `TerrainField`, not just a generated `World`. `TerrainEnv` carries the cache dir (`$XDG_CACHE_HOME/<game>/terrain`, else `~/.cache/<game>/terrain`; tested by `the_cache_follows_the_xdg_rules`) and a thread count. The game shares its world through a process-wide `OnceLock<Arc<World>>` that both the hook and `Game::chunk_source`/`new` read, so it is generated once (`games/demo/src/island.rs` `prepare`/`world`). A binary that runs several games calls `oxel_app::run_with::<G>(&client, args)` (the demo strips `--island`).

**Loading.** `crates/oxel-app/src/boot.rs`: `Boot` runs the hook on a "terrain" thread; `poll()` never blocks and returns Waiting, Started(Terrain) or Running. In a window (`window.rs`) each Waiting frame draws a loading frame (an empty snapshot, a plain unlit frame, plus a "Generating the world..." label); on Started it calls `Renderer::set_terrain` and only then builds the session, so tick 0 is the same as headless. Headless (`headless.rs`) calls the hook on the main thread and `set_terrain` before the runner starts. Criterion 2's event-loop half: `boot::tests::frames_keep_coming_while_the_terrain_builds` polls 200 frames while a gated hook is still running (each poll under 20 ms, measured slowest ~3 us; nothing ticks), then the session starts and replays to the same dump as one that never waited.

**Island.** `games/demo/src/island.rs`: `Island` game streaming `TerrainChunk`s from `small.ron` with heightfield colliders, floating origin and per-chunk water, a `Swimmer` player, the meadow sky clock (Hasten works), footsteps and splashes. She starts 10 m inland of the beach nearest the highest ridge, facing the nearest sea cell. Script `games/demo/tests/scripts/island.input.ron` (1200 ticks): third person, sprint down the beach, wade (tick ~360), swim (~450), turn back while swimming (510-569), wade out (~720), walk out (~930) and up the slope, ending at y 2.0 m.

**Criterion 1.** `games/demo/tests/island.rs::the_island_walk_matches_goldens`: two fresh headless processes on lavapipe sharing one temporary `XDG_CACHE_HOME` (the first generates and writes the cache, asserted; the second loads it) give equal dumps at 500 and 1200 and equal shots; the dump at 500 has `mode: Swimming`, at 1200 `mode: Walking`; goldens `island-{0000,0240,0420,0540,0780,1200}.png` and `island-1200.ron`. The shots, which I looked at: 0, first person over grassy dune to a calm blue sea with a headland at left under a clear morning sky; 240, third person, she sprints down the sand toward the sea, her shadow on the sand beside her; 420, chest-deep in the sea, wading out, the shore faint at left; 540, swimming mid-turn, only her head above the water, the beach strip on the horizon at right; 780, wading back toward the island, the beach and a big rock slope lit by the sun ahead, her shadow on the water at left; 1200, running up the grassy slope with the mountainside at right. All terrain is the renderer's terrain path (`set_terrain` via the hook, streamed patches, water surface), lit by the sun.

**Criterion 2.** `island.rs::a_replay_session_reaches_the_headless_dump`: `Session::<Island>::replay` (what `replay` drives from a window) advanced with uneven 1 to 50 ms frames plus 200 ms stalls reaches exactly the golden headless dump. I did not open a real window (the tests run beside a live desktop); the windowed path differs from this only by the loading frames before the session exists.

**Criterion 3.** `games/demo/tests/island_world.rs` (its own process, so counts are exact): after the hook, `Arc::strong_count(world) == 2` (the static and the renderer's `WorldField`); after `SimRunner::<Island>::new`, `Arc::ptr_eq(runner.game.world(), world)` and the count is 4 (the game and its `TerrainSource`); `island::generations() == 1`; dropping the terrain gives 3. Code: `client::island_terrain` -> `island::prepare` -> `walk::terrain(world, ..)` -> `WorldField::new(Arc::clone(world))`; `Island::chunk_source` -> `TerrainSource::new(Arc::clone(world()))`.

**Criterion 4.** `docs/terrain.md` "A game on generated terrain" has a minimal example; SPEC 5.10 (Client fields, `run_with`), 5.19 (A game's terrain) and 7.11 (In the runner) updated; README gains the island usage and the `make flight` line. Existing goldens: none were re-blessed (git status shows only new island goldens); `make lint` clean; `make test` exit 0, 59 test binaries ok, none failed, every existing golden passing.

**Merge with master (WP-0044, WP-0045).** Merged with `git merge --no-commit master` (approved as WP-0052-A1). The merge is left uncommitted for wpo to commit. How the conflicts were resolved:
- `Client` keeps both `terrain` and `autosave_minutes`.
- `window::run` still returns `(result, session)` and calls `app.finish_write()` after the event loop.
- Saves and autosave are set up by `App::start_saves` once a session exists. The gallery gets them before `run_app`, as on master. A game with terrain gets them after every redraw, the first being the frame `Poll::Started` creates the session, so the autosave clock starts at the session's first tick. Before that, `saves` is `None`, so F5, F6 and F9 fall through and are ignored like other game input.
- The save helpers read the session through `Boot::session`/`session_mut`, and `redraw` returns `(bool, MenuAction)`; loading frames return `MenuAction::None`.
- The demo's `client::gallery()` uses `saves::AUTOSAVE_MINUTES`. `client::island()` sets `autosave_minutes: 0`, because the `Island` game doesn't save its state.
- After the merge: `make lint` is clean, and `make test` exits 0 with 63 test-result lines and none failed. That includes every existing golden, the island goldens and `save_session.rs`.

**Second merge with master (WP-0053, client defaults; approved as WP-0052-A2).** Left uncommitted for wpo.
- **Conflicts:** they were in `crates/oxel-app/src/lib.rs`, SPEC 5.10 and `games/demo/src/main.rs`.
- **The terrain option:** it follows the new constructor style. `Client::new` sets `terrain: None`, and a `.terrain(TerrainFn)` setter sets it, documented with the other defaults in the doc comment and in SPEC 5.10. SPEC 5.10 still names `run_with`.
- **Demo clients:** `client::gallery()` and `client::island()` now build on a shared `base()`, which sets name, version, assets, bindings and sounds. The island adds `.look(walk::look()).terrain(island_terrain).autosave_minutes(0)`.
- **`docs/terrain.md`:** its example now uses `Client::new(..).bindings(..).terrain(terrain)`.
- **Checks:** `make lint` is clean, and `make test` exits 0 with 61 test-result lines and none failed.

Review 1 R1-F1 is fixed: SPEC 5.19, `docs/terrain.md` and this Handoff now say "a plain frame", not the sky.

**Notes.** `oxel-terrain` is now a non-optional dependency of `oxel-demo` (the sim library's island needs it). The headless island test takes about 3 minutes in a debug build (two 1200-tick lavapipe runs).
