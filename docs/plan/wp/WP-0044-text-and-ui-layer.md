---
id: WP-0044
title: Render an immediate-mode UI with text and HUD elements
milestone: M4
lane: life
status: done
depends_on: []
builder: code-hard
reviewer: review
owns: [crates/oxel-render/**, crates/oxel-app/**, crates/oxel-asset/**, SPEC.md, games/demo/**]
delegate: none
mode: single
skills: []
---

## Goal
Provide an immediate-mode 2D UI and text rendering system drawn cleanly after the display transform at display resolution, featuring HUD elements, panels, lists, font rendering, input routing, and a debug overlay.

## Context
- SPEC 13 M4 outline: "debug text overlay, audio".
- **Resolution and Scale Decision**:
  - Decision: **Native display resolution with integer UI scale**.
  - Why: Oxel's 3D canvas renders at 384x216, then integer-upscales to the window (e.g. 5x for 1080p, 6x for 1440p). Rendering UI text into the 384x216 internal canvas severely limits legible text capacity (a 216p canvas fits only ~15 lines of tiny 8px text, unreadable for quest logs, dialogue trees, and inventory tooltips). Drawing UI after the display upscale at native display resolution using clean integer-scaled fonts (16px or 24px) allows sharp, legible typography and crisp borders while keeping the 384x216 3D pixel-art aesthetic underneath completely untouched.
- **Font**: Bitmap font atlas packed at build time or SDF font from a CC0/OFL source (such as Liberation or Proggy/Unifont). Checked with `cargo tree` to guarantee pure-Rust execution without C dependencies. Proposed lightweight font rasterizer/parser: pure-Rust bitmap atlas or `fontdue` (pure Rust, no C builds).
- **UI Architecture**: Lightweight immediate-mode API (`UiContext`): `label`, `button`, `panel`, `list`, `progress_bar` (health/stamina), `slider`. No heavy external GUI frameworks (CLAUDE.md: "no egui, no editor").
- **Input routing**: When interactive UI is active (e.g. menu open, mouse cursor unlocked), input events are consumed by the UI layer and blocked from game action inputs (5.4).
- **Debug overlay**: Displays live performance stats (FPS, frame times from `--profile`, memory, camera coordinates, tick count).
- **Headless mode**: UI renders into the presented capture image (`display-000060.png`), verified by golden tests.

- **Orchestrator ruling after review 1:** the new `font` asset kind (`assets/font/*.ron`, `FontId`) is approved under the owner's delegation. Document it in SPEC 5.6 (asset kinds, typed IDs) and section 9 (its format, validation and source licence), as for the other kinds, and list it in the Handoff.

## Deliverables
- Font asset format and atlas compiler in `oxel-asset`.
- Immediate-mode UI layout and draw list builder in `oxel-app` / `oxel-render`.
- UI GPU present pass rendering over display output.
- Input routing between UI interaction and game simulation actions.
- HUD elements (health, stamina bar, crosshair) and debug text overlay.
- Headless golden tests of UI screens.
- SPEC 5.10 and 13 updates.

## Steps
- [x] Implement font atlas loader and text layout in `oxel-asset`.
- [x] Implement immediate-mode UI drawing primitives (text, textured quads, 9-patch frames).
- [x] Implement GPU UI render pass after display upscale.
- [x] Implement input routing in `oxel-app` (pointer release/capture, event consumption).
- [x] Build HUD components (health/stamina) and debug performance overlay.
- [x] Add headless golden tests and document UI architecture in SPEC.

## Acceptance criteria
1. Text renders crisply at display resolution without blurry interpolation or distortion.
2. Immediate-mode buttons, panels and scrolling lists respond correctly to mouse clicks and keyboard focus.
3. When an interactive menu is open, camera and movement inputs are blocked from the game.
4. Debug text overlay accurately displays tick count, FPS, and player coordinates.
5. Headless runs render UI elements cleanly in `--display` output, verified by golden tests.
6. Pure Rust verified via `cargo tree` (no non-Rust dependencies).
7. `make lint` and `make test` pass.

## Verify
```
cargo test -p oxel-asset
cargo test -p oxel-render
cargo test -p oxel-app
cargo test -p oxel-demo --test ui
```

## Out of scope
- Complex rich text/HTML parsing.
- In-game full developer editor (SPEC explicitly designates non-goal).

## Progress log
- 2026-11-10 14:16 [runner] round 1 started for builder code-hard
- 2026-11-10 14:36 [builder agy-gemini-flash-high] Implement font atlas loader and text layout in oxel-asset
- 2026-11-10 14:55 [builder agy-gemini-flash-high] Implement immediate-mode UI drawing primitives
- 2026-11-10 14:55 [builder agy-gemini-flash-high] Implement GPU UI render pass after display upscale
- 2026-11-10 15:09 [builder agy-gemini-flash-high] Implement input routing in oxel-app
- 2026-11-10 15:21 [builder agy-gemini-flash-high] Build HUD components and debug performance overlay
- 2026-11-10 15:30 [builder agy-gemini-flash-high] Add headless golden tests and document UI architecture in SPEC
- 2026-11-10 15:34 [runner] builder session ran on agy-gemini-flash-high
- 2026-11-10 15:34 [runner] verification skipped: the builder's wpo verify passed on this tree (only the WP file changed since)
- 2026-11-10 15:34 [runner] no route for the reviewer (review): no route left for 'review'. Failed here: none. Unavailable: agy-opus-5.5-high: agy 3p-weekly 93% >= 85%; claude-opus-high: 5h 98.0% >= 85%; claude-opus-xhigh: 5h 98.0% >= 85%; claude-opus-medium: 5h 98.0% >= 85%; agy-opus-5.5-medium: agy 3p-weekly 93% >= 85%; round not counted; status review; run stopped
- 2026-11-10 16:12 [runner] status is review; re-verifying and re-reviewing without a builder session
- 2026-11-10 16:12 [runner] verification skipped: the builder's wpo verify passed on this tree (only the WP file changed since)
- 2026-11-10 16:24 [runner] reviewer session ran on claude-opus-high
- 2026-11-10 16:24 [runner] review 1 requested changes: R1-F1, R1-F2, R1-F3, R1-F4
- 2026-11-10 16:24 [runner] round 2 started for builder code-hard
- 2026-11-10 16:35 [builder claude-opus-medium] Round 2: fixed R1-F1 to R1-F4 and most non-blocking findings, font asset kind documented in SPEC 5.6 and 9.10, golden ui-060 re-rendered; make lint clean; make test was still running at handoff; next is wpo verify
- 2026-11-10 16:44 [builder claude-opus-medium] The background make test run was killed at its time limit with no result; the next session must run make test itself before wpo verify
- 2026-11-10 16:44 [runner] builder session ran on claude-opus-medium
- 2026-11-10 16:44 [runner] builder session handed off (your context reached 180,270 tokens (the handoff point is 180,000)); round not counted; a fresh session continues from its handoff
- 2026-11-10 16:44 [runner] round 2 started for builder code-hard
- 2026-11-10 16:55 [builder claude-opus-medium] Round 2 checks: cargo test -p oxel-demo --test ui 5 of 5 ok; make test exit 0 with 50 ok test binaries and no failures; next wpo verify
- 2026-11-10 16:57 [runner] builder session ran on claude-opus-medium
- 2026-11-10 16:57 [runner] verification skipped: the builder's wpo verify passed on this tree (only the WP file changed since)
- 2026-11-10 17:00 [runner] reviewer session ran on claude-opus-high
- 2026-11-10 17:00 [runner] verified and review passed; done

## Review
### Review 1, round 1 (claude-opus-high for review, 2026-11-10 16:24)
I found three blocking problems: buttons and lists don't respond to clicks or keys in windowed play; the list doesn't scroll; and in third person the debug overlay shows the camera position, not the player's. The Try-it text also says Tab closes the menu, which it doesn't. `make lint` and `make test` both pass (50 test binaries, no failures). `cargo test -p oxel-demo --test ui` passes 3 of 3, and Try-it step 2 runs and writes `target/ui-preview/display-000060.png`.

The findings ledger has no open findings from earlier reviews to rule on.

FINDING R1-F1 BLOCKING crates/oxel-app/src/window.rs:254
  Basis: AC2, "Immediate-mode buttons, panels and scrolling lists respond correctly to mouse clicks and keyboard focus."
  Problem: In windowed play, events reach `UiContext` through `on_event` (`window.rs:211`) between redraws. Then `redraw` calls `begin_frame` (`window.rs:254`) before the game's UI callback runs. `begin_frame` (`crates/oxel-app/src/ui.rs:261-269`) clears `mouse_clicked`, `mouse_released`, `enter_pressed`, `space_pressed`, `up_pressed` and `down_pressed`. So when `button` and `list` run, every click, Enter, Space and arrow press is already gone. Resume and Close never trigger, and list selection never changes. Only hover, Tab focus cycling and Escape (read straight away by `take_escape`) still work. The tests miss this because they call `begin_frame` before `on_event` (`ui.rs:595-600`, `games/demo/tests/ui.rs:137-139`), the opposite of the real order.
  Fix: Clear the one-shot flags at the end of the frame (after the UI callback), not in `begin_frame`. Add a test that uses the real order: on_event → begin_frame → widget.

FINDING R1-F2 BLOCKING crates/oxel-app/src/ui.rs:424
  Basis: AC2, "...scrolling lists respond correctly to mouse clicks and keyboard focus."
  Problem: `list` has no scroll offset. Items that don't fit the rect are dropped with `break`, and `scroll_delta`, which `on_scroll` adds to, is never read. With the keyboard, `*selected` can move to an item that is never drawn.
  Fix: Keep a scroll offset per list id, apply `scroll_delta` when the list is hovered, keep the selected item in view, and add a test.

FINDING R1-F3 BLOCKING crates/oxel-app/src/ui.rs:54
  Basis: AC4, "Debug text overlay accurately displays tick count, FPS, and player coordinates." Reproduced with `target/debug/oxel-demo headless --adapter software --script games/demo/tests/scripts/tour.input.ron --ticks 400 --shots 400 --dumps 400 --display 768x432 --out target/ui-tp`. The tour switches to third person at tick 350. At tick 400:
  - the overlay in `display-000400.png` shows `POS: 9.30, 1.74, 7.23`;
  - the dump `state-000400.ron` has the player's `feet: (12.319…, 0.142…, 7.209…)`.
  Problem: `debug_stats` reports `snapshot.camera.pos`. In third person that is the camera boom, about 3 m away from the player.
  Fix: Report the player's position (for example, a position the game supplies through `UiState` or `DebugStats`), or show both the camera and the player position with clear labels.

FINDING R1-F4 BLOCKING docs/plan/wp/WP-0044-text-and-ui-layer.md:94
  Basis: Review rule, "Check that the WP's '## Try it' section gives commands that exist and would show the work (a wrong or missing command is BLOCKING)."
  Problem: Step 3 says "click buttons or select items, and press `Tab` or `Escape` to close". Tab only opens the menu. Opening is intercepted only when `!self.router.is_ui_focused()` (`window.rs:433`). Once the menu is open, Tab goes to `Route::Ui(Key(Tab))`, and `on_event` treats it as focus cycling, so nothing closes the menu. Clicking buttons and selecting items also doesn't work (R1-F1). The demo's hint "TAB: Navigate / Close" (`games/demo/src/ui.rs:120`) and the SPEC's "Tab toggles in-game menus" are wrong in the same way.
  Fix: Either make Tab close the menu (and drop Tab as the focus-cycling key, or use another), or correct step 3, the demo hint and the SPEC to say Escape closes it. Fix R1-F1 so step 3 shows working widgets.

FINDING R1-F5 NON-BLOCKING crates/oxel-asset/src/library.rs:656
  Basis: The deliverable is "Font asset format and atlas compiler in `oxel-asset`". As built, any game that adds a `font/*.ron` asset gets unreadable text. No asset in the current tree is a font, which is why this is not blocking.
  Problem:
  - `FontData::from_def(name, font_def, None)` never receives atlas bytes, and `FontDef::data` is never read. Every loaded font's atlas is solid white (`font.rs:206`), so every glyph draws as a white block.
  - `Renderer::new` uploads `assets.default_font()`, which is the first loaded font. The demo, however, lays out text with the built-in `FontData::default_font()` (`games/demo/src/ui.rs:13`). Once a font asset exists, the UVs and the uploaded atlas no longer match.
  - No test parses a font RON file through `AssetSet::build`.
  Fix: Decode the atlas from the asset (or a PNG binary beside it), give the UI callback access to the renderer's font, and add a build test for a font asset.

FINDING R1-F6 NON-BLOCKING SPEC.md:182
  Basis: The SPEC is the approved design, and several claims added in this WP don't match the code.
  Problem:
  - SPEC.md:182 says "4x for 4K", but `recommend_scale(2160)` returns 3 (`ui.rs:156`, test at `ui.rs:584`).
  - SPEC.md:183 says "single-channel alpha texture atlas", but the atlas is RGBA8 (`font.rs:63`, `render/ui.rs:479`).
  - SPEC.md:183 says "fallback glyph replacement", but unknown characters are silently dropped. The golden shows `CAM: yaw 0.0 pitch 0.0` with the `°` from `ui.rs:534` missing.
  - SPEC.md:184 claims "rounded rectangle quads", which don't exist, and `UiContext` never emits 9-patches.
  - SPEC.md:185 names `EventRouter`, but the type is the crate-private `Router`. Cursor events don't go through it at all (`window.rs:409-421`).
  - The code cites "SPEC 9.8" for the font format (`format.rs:1`, `format.rs:684`, `font.rs:1`), but 9.8 is "Input script and recording". No font format section exists.
  Fix: Make the SPEC text match the code (or the code match the text), add a fallback glyph, and fix the section references.

FINDING R1-F7 NON-BLOCKING games/demo/src/ui.rs:23
  Basis: The HUD health bar shows made-up data.
  Problem:
  - The demo never spawns a `Health` component, so the bar always shows the `unwrap_or((100, 100))` fallback.
  - The query takes the first `Health` it finds in the world, which need not be the player's.
  - Stamina is divided by a hard-coded 100 instead of `Gaits::stamina`.
  Fix: Query the player's own health, or leave the bar out until the player has health. Use the walker's stamina maximum.

FINDING R1-F8 NON-BLOCKING games/demo/src/ui.rs:10
  Basis: Rust CLAUDE.md, "Global state: none by default. If something truly must be global, use `std::sync::LazyLock` or `OnceLock`".
  Problem: The menu selection is a `static AtomicUsize`. This is forced by `UiFn` being a plain `fn` that has nowhere to keep game state.
  Fix: Give `UiFn` (or `Client`) somewhere to keep UI state, for example a `&mut` state argument, and drop the static.

FINDING R1-F9 NON-BLOCKING crates/oxel-app/src/window.rs:433
  Basis: The router already ignores synthetic presses for the release key so that focus changes don't trigger actions. The Tab intercept skips that check.
  Problem: The Tab-opens-menu check ignores `is_synthetic`. When the window gains focus with Tab held (for example after Alt+Tab), winit's synthetic press opens the menu and releases the pointer.
  Fix: Require `!is_synthetic && !event.repeat` in the Tab intercept.

FINDING R1-F10 NON-BLOCKING crates/oxel-app/src/ui.rs:370
  Basis: AC1 asks for crisp text. Glyph quads are never snapped to whole pixels.
  Problem: Centred positions such as `(sw - menu_w) * 0.5` (`games/demo/src/ui.rs:81`) land on half pixels for odd window widths. With nearest sampling, pixel centres then fall exactly on texel edges, so glyph columns can come out uneven. Also, 16 px glyphs are centred in 10 to 14 px bars, so the HP and stamina labels spill past the bar (visible in `ui-060.png`).
  Fix: Round text and rect origins to whole pixels in `push_text` or `push_quad`, and size bars to fit the line height.

FINDING R1-F11 NON-BLOCKING games/demo/tests/ui.rs:184
  Basis: Test hygiene and the project's golden convention ("CI's renders are the reference").
  Problem:
  - If the golden file is missing, the test writes it and passes, so a lost golden goes unnoticed in CI. `check_golden` already handles `OXEL_BLESS` itself (`crates/oxel-render/src/image.rs:295-304`).
  - In headless runs the overlay shows a fixed `FPS: 60.0 (16.67 ms)` (`headless.rs:242-243`) with no sign that it isn't measured.
  Fix: Call `check_golden` alone, and label the headless FPS as fixed (or take it from `--profile`).

FINDING R1-F12 NON-BLOCKING crates/oxel-asset/src/library.rs:2158
  Basis: The diff should stay focused on the task.
  Problem: The input string of the unrelated test `locations_skip_comments_and_find_the_right_occurrence` was changed (`)"#` became `    )\n"#`). Nothing explains why.
  Fix: Revert it, or explain why this WP needed it.

FINDING R1-F13 NON-BLOCKING crates/oxel-render/src/ui.rs:460
  Basis: Rust CLAUDE.md, "Avoid `as` casts that can truncate or wrap: use `From`, `TryFrom`, or a checked method."
  Problem: `index_count as u32` (`render/ui.rs:460`) and `self.frames as f32` (in `FpsCounter::update`, `window.rs`) are unchecked casts.
  Fix: Use `u32::try_from(...)` for the index count, and `f32::from` or a checked conversion for the frame count.

I found nothing wrong in these areas:
- **Input blocking (AC3):** Router keys and buttons go to the UI while it is focused, mouse motion is gated by `is_grabbed()` (`window.rs:476`), and opening the menu while grabbed releases the pointer and all held inputs.
- **Display pass (AC5):** UI is drawn after the display upscale, into both the display capture and the window surface, with a separate pipeline for the surface format.
- **Determinism:** The UI never writes to the simulation, and `measuring_leaves_the_simulation_alone` still passes.
- **Dependencies (AC6):** No `Cargo.toml` or `Cargo.lock` changes, so no new dependencies.
- **Changed-files rules:** `README.md` and `Cargo.lock` are untouched.

ORCHESTRATOR: This WP adds a new asset kind, `font` (`assets/font/*.ron`, in `KINDS` and the generated `FontId`), but SPEC 5.6 and section 9 don't describe it. Adding a data format changes the approved design, which needs the user's approval. The WP's deliverables list only "SPEC 5.10 and 13 updates".

VERDICT: CHANGES_REQUESTED
### Review 2, round 2 (claude-opus-high for review, 2026-11-10 17:00)
## Review 2 of WP-0044: verdict PASS

All four open findings from review 1 are fixed, and I found no new blocking problems. I didn't edit any files.

**What I ran:**
- `cargo test -p oxel-app`: 34 passed.
- `cargo test -p oxel-asset font`: 7 passed.
- Try it step 2 (`target/debug/oxel-demo headless … --ticks 400 --shots 60,400 --dumps 400 --display 768x432 --out target/ui-preview`) worked.
  - I couldn't run `cargo build -p oxel-demo` because the rules here don't allow it. The existing binary is newer than every file under `crates/` and `games/`, so it reflects this tree.
  - `display-000400.png` shows `POS: 12.32, 0.14, 7.21`, matching `feet: (12.319…, 0.142…, 7.209…)` in `state-000400.ron`, and `CAM: 9.30, 1.74, 7.23` matching `eye`.
  - `display-000060.png` shows the stamina bar with its label inside it, the crosshair, and an overlay marked `FPS: 60.0 (fixed, headless)`.
- I didn't re-run the Verify commands or `make lint`/`make test`; the runner and the builder report them passing.

RULING R1-F1 RESOLVED: Clicks, Enter, Space, the arrow keys and the wheel are now cleared by `UiContext::end_frame` (`crates/oxel-app/src/ui.rs:308-318`), which `window.rs:271` and `headless.rs:144` call after the game's UI callback. `begin_frame` (`ui.rs:277-304`) only applies Tab focus moves. The tests now use the real order (events, then `begin_frame`, widgets, `end_frame`): `a_click_between_frames_reaches_the_button` (`ui.rs:716`) and `a_click_on_resume_closes_the_menu` (`games/demo/tests/ui.rs:147`) both pass.

RULING R1-F2 RESOLVED: `list` keeps a scroll offset per ID (`ui.rs:465-483`), scrolls with the wheel only while hovered, keeps the selection in view, and draws a scroll bar. The demo list has seven places in a list that shows three (floor(77/23) = 3), so it scrolls. Three tests cover keys, wheel and clicks, and they pass.

RULING R1-F3 RESOLVED: The demo fills `DebugStats::player_pos` from the player's feet (`games/demo/src/ui.rs:27-36`), and the overlay shows POS (player) and CAM (camera) on separate lines. The tick-400 capture above matches the dump.

RULING R1-F4 RESOLVED: Step 3 of Try it now matches the code. Tab opens the menu (`window.rs:433-450`), Tab and Shift+Tab move focus, Enter and Space press the focused button, and Escape closes the menu and recaptures the pointer through `take_escape` and `set_ui_focus(false)` (`window.rs:210-216`). It also says the list holds seven places and shows three. The demo hint (`games/demo/src/ui.rs:121-128`) and SPEC 5.10 say the same.

FINDING R2-F1 NON-BLOCKING crates/oxel-asset/src/library.rs:659
  Basis: SPEC 5.6 now says font errors "are located at the offending glyph". In SPEC 9.10's own example the error lands on another line.
  Problem: Glyph errors are located with `r.at(file, &format!("{c:?}"), …)`, which finds the first `'c'` in the file. The SPEC 9.10 example puts `fallback: '?'` on line 3, before the `'?'` glyph, so any error in that glyph points at the fallback line. For a duplicate glyph it points at the first definition, not the second. The library test passes only because its font has no `fallback:` line.
  Fix: Search for `ch: '<c>'`, and use `nth(…, 1)` for `Duplicate`.

FINDING R2-F2 NON-BLOCKING crates/oxel-app/src/window.rs:273
  Basis: SPEC 5.10 says input goes to the UI "while a menu is open (`UiContext::is_interactive`)". The runner only keeps the router in step with that flag in one direction.
  Problem: `redraw` drops the router's UI focus when the game closes the menu, but not the other way round. If a game's UI callback opens a menu itself with `ui.set_interactive(true)`, for example on a game event, the menu is drawn while keys, buttons and mouse motion still go to the game. The demo only opens the menu with Tab, so this doesn't happen today.
  Fix: When `is_interactive() && !router.is_ui_focused()`, call `set_ui_focus(true)` and apply the route it returns (Release).

FINDING R2-F3 NON-BLOCKING crates/oxel-app/src/window.rs:433
  Basis: The Tab-opens-menu rule lives in the engine for every game.
  Problem: The check doesn't look at `client.ui`. In a game with `ui: None` that doesn't bind Tab, pressing Tab releases the pointer and sends all input to a menu that is never drawn, until Escape. No such game exists in this tree.
  Fix: Also require `self.client.ui.is_some()` before treating Tab as opening the menu.

FINDING R2-F4 NON-BLOCKING crates/oxel-asset/src/format.rs:1
  Basis: The section references should match SPEC.md.
  Problem: The module comment now says "SPEC 9.1 to 9.8". SPEC 9.8 is the input script format, and the font format this file adds is 9.10 (SPEC.md:1048).
  Fix: Change it to "SPEC 9.1 to 9.7 and 9.10".

I found nothing wrong in these areas:
- **Input blocking (AC3):** Keys and buttons go to the UI while it has focus. Presses reach the game only while the pointer is grabbed, and opening the menu while grabbed releases every held input, so nothing stays held. Pointer motion is gated by `is_grabbed()`, and window focus changes don't regrab while the UI has focus.
- **Text and display pass (AC1, AC5):** Quads snap to whole pixels, the atlas is sampled nearest, and the UI pass draws after the upscale into both the display capture and the window surface, which are both sRGB.
- **Font format:** The SPEC 9.10 rules match `FontData::from_def`, the atlas is packed with real glyph ink, a fallback glyph is used, and the game's build script checks fonts through `validate_with` → `lib.build()`.
- **Determinism:** The UI only reads `&World` and the snapshot and never writes to the simulation.
- **Dependencies (AC6):** No changes to any `Cargo.toml`, `Cargo.lock` or `README.md`.

VERDICT: PASS

## Try it
1. Run all unit and golden tests for the UI:
   ```
   cargo test -p oxel-demo --test ui
   ```
2. Run oxel-demo headless with display capture, through the switch to third person at tick 350:
   ```
   cargo build -p oxel-demo
   target/debug/oxel-demo headless --adapter software --script games/demo/tests/scripts/tour.input.ron --ticks 400 --shots 60,400 --dumps 400 --display 768x432 --out target/ui-preview
   ```
   `target/ui-preview/display-000060.png` shows the stamina bar, the crosshair and the debug overlay (TICK, FPS marked "fixed, headless", POS, CAM, LOOK, OBJS). In `display-000400.png` (third person) POS reads `12.32, 0.14, 7.21`, the player's `feet` in `state-000400.ron`, and CAM the camera boom at `9.30, 1.74, 7.23`.
3. In windowed play (`cargo run -p oxel-demo -- play`), press `Tab` to open the menu; the pointer is released and the camera and walking stop responding. Click Resume or Close Menu, or press `Tab` to move the gold focus outline and `Enter` to press the focused button. In the location list, click a place, use Up and Down while it has focus, or scroll it with the wheel: it has seven places and shows three, with a scroll bar. Press `Escape` to close the menu and recapture the pointer.

## Handoff
Round 2 answers review 1.
- R1-F1: `UiContext::end_frame` (crates/oxel-app/src/ui.rs) now clears one-shot input after the game's callback; `begin_frame` only applies Tab focus moves. Window and headless frames call it. Tests use the real order (events, begin_frame, widgets, end_frame).
- R1-F2: `list` keeps a scroll offset per ID, scrolls with the wheel while hovered, keeps the selection in view and draws a scroll bar. The demo list has seven places in a three-row list.
- R1-F3: `DebugStats::player_pos`, filled by the demo from the player's feet (`oxel_demo::ui::debug_stats`); the overlay shows POS (player) and CAM (camera) on separate lines.
- R1-F4: Escape closes the menu; Tab opens it and then moves focus. Try it, the demo hint and SPEC 5.10 say so.
- Non-blocking: font assets are now a text format (glyph rows, SPEC 9.10) packed into a real atlas, with build-time checks located at the glyph and a fallback glyph; the UI callback gets the renderer's font through `UiState::font`; SPEC 5.10 now matches the code; the static `AtomicUsize` and `OnceLock` are gone (`UiContext::memory`); the Tab intercept ignores synthetic and repeat presses; quads snap to whole pixels and bars fit their labels; the HP bar shows only when the player has `Health` (the demo player has none), and stamina divides by `Gaits::stamina`; the golden test no longer writes a missing golden; FPS in headless runs is labelled fixed; the unrelated test string is reverted; the two `as` casts are checked.
- Orchestrator ruling: the `font` asset kind (`assets/font/*.ron`, `FontId`) is documented in SPEC 5.6 (kinds, typed IDs, validation) and the new SPEC 9.10 (format, validation, licence).
- Golden `games/demo/tests/golden/ui-060.png` was re-rendered on lavapipe for the new overlay text and HUD; CI's render is the reference.
