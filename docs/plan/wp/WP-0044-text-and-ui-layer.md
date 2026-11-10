---
id: WP-0044
title: Render an immediate-mode UI with text and HUD elements
milestone: M4
lane: life
status: todo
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
  - Why: Oxel's 3D canvas renders at 384x216, then integer-upscales to the window (e.g. 5x for 1080p, 6x for 1440p). Rendering UI text into the 384x216 internal canvas severely limits legible text capacity (a 216p canvas fits only ~15 lines of tiny 8px text, unreadable for quest logs, dialogue trees, and inventory tooltips). Drawing UI after the display upscale at native display resolution using clean integer-scaled fonts (16px or 24px) allows sharp, legible typography and crisp borders while keeping the 3D pixel-art aesthetic underneath completely untouched.
- **Font**: Bitmap font atlas packed at build time or SDF font from a CC0/OFL source (such as Liberation or Proggy/Unifont). Checked with `cargo tree` to guarantee pure-Rust execution without C dependencies. Proposed lightweight font rasterizer/parser: pure-Rust bitmap atlas or `fontdue` (pure Rust, no C builds).
- **UI Architecture**: Lightweight immediate-mode API (`UiContext`): `label`, `button`, `panel`, `list`, `progress_bar` (health/stamina), `slider`. No heavy external GUI frameworks (CLAUDE.md: "no egui, no editor").
- **Input routing**: When interactive UI is active (e.g. menu open, mouse cursor unlocked), input events are consumed by the UI layer and blocked from game action inputs (5.4).
- **Debug overlay**: Displays live performance stats (FPS, frame times from `--profile`, memory, camera coordinates, tick count).
- **Headless mode**: UI renders into the presented capture image (`display-000060.png`), verified by golden tests.

## Deliverables
- Font asset format and atlas compiler in `oxel-asset`.
- Immediate-mode UI layout and draw list builder in `oxel-app` / `oxel-render`.
- UI GPU present pass rendering over display output.
- Input routing between UI interaction and game simulation actions.
- HUD elements (health, stamina bar, crosshair) and debug text overlay.
- Headless golden tests of UI screens.
- SPEC 5.10 and 13 updates.

## Steps
- [ ] Implement font atlas loader and text layout in `oxel-asset`.
- [ ] Implement immediate-mode UI drawing primitives (text, textured quads, 9-patch frames).
- [ ] Implement GPU UI render pass after display upscale.
- [ ] Implement input routing in `oxel-app` (pointer release/capture, event consumption).
- [ ] Build HUD components (health/stamina) and debug performance overlay.
- [ ] Add headless golden tests and document UI architecture in SPEC.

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
```

## Out of scope
- Complex rich text/HTML parsing.
- In-game full developer editor (SPEC explicitly designates non-goal).

## Progress log

## Review

## Try it

## Handoff
