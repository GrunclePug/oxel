//! Tests for HUD components, debug performance overlay, and interactive menu in `oxel-demo`.

use std::path::{Path, PathBuf};
use std::process::Command;

use oxel_app::{KeyCode, MouseButton, UiContext, UiDrawList, UiEvent, UiState};
use oxel_asset::FontData;
use oxel_core::glam::DVec3;
use oxel_core::{CameraState, Health, Sim, Snapshot, Tick};
use oxel_demo::ui::{debug_stats, draw_ui};
use oxel_demo::{BODY, Player, gait_anim};
use oxel_physics::Walker;
use oxel_render::{Image, Tolerance, check_golden};

fn manifest() -> &'static Path {
    Path::new(env!("CARGO_MANIFEST_DIR"))
}

fn script(name: &str) -> PathBuf {
    manifest().join(format!("tests/scripts/{name}.input.ron"))
}

fn headless(args: &[&str], script: &Path, out: &Path) {
    let status = Command::new(env!("CARGO_BIN_EXE_oxel-demo"))
        .args(["headless", "--adapter", "software"])
        .args(args)
        .arg("--script")
        .arg(script)
        .arg("--out")
        .arg(out)
        .status()
        .expect("run oxel-demo");
    assert!(
        status.success(),
        "oxel-demo headless {args:?} failed: {status}"
    );
}

const FEET: DVec3 = DVec3::new(12.0, 0.25, 7.0);

fn create_test_sim() -> Sim {
    let mut sim = Sim::new(42);
    let walker = Walker::new(BODY, FEET, 0.0, 0.0, 85.0);
    sim.spawn((
        Player {
            ground: None,
            walker,
            eye: FEET + DVec3::new(0.0, 1.6, 0.0),
            anim: oxel_core::AnimState::new(oxel_core::Clip::new(gait_anim(walker.gait), Tick(0))),
        },
        Health::new(100),
    ));
    sim
}

/// A third-person camera: on a boom metres behind and above the player.
fn snapshot() -> Snapshot {
    Snapshot {
        tick: Tick(120),
        camera: CameraState {
            pos: DVec3::new(9.3, 1.74, 7.23),
            yaw: 0.5,
            pitch: -0.2,
            roll: 0.0,
            vfov: 60.0f64.to_radians(),
        },
        ..Default::default()
    }
}

const SCREEN: (u32, u32) = (1920, 1080);

/// One windowed frame in the runner's order: the input since the last frame
/// reaches the context, then `begin_frame`, the game's UI, and `end_frame`.
fn frame(ui: &mut UiContext, sim: &Sim, events: &[UiEvent]) -> UiDrawList {
    let font = FontData::default_font();
    let snapshot = snapshot();
    for e in events {
        ui.on_event(e);
    }
    ui.begin_frame(SCREEN, UiContext::recommend_scale(SCREEN.1));
    let state = UiState {
        snapshot: &snapshot,
        world: &sim.world,
        font: &font,
        fps: 60.0,
        frame_time_ms: 16.6,
        measured: true,
        screen_size: SCREEN,
    };
    let mut list = UiDrawList::with_white_uv(font.white_uv());
    draw_ui(&state, ui, &mut list);
    ui.end_frame();
    list
}

fn key(code: KeyCode) -> UiEvent {
    UiEvent::Key(code, true)
}

#[test]
fn hud_elements_and_debug_overlay_render_geometry() {
    let sim = create_test_sim();
    let mut ui = UiContext::new();
    let list = frame(&mut ui, &sim, &[]);
    assert!(
        list.vertices.len() > 100,
        "HUD + debug overlay should generate multiple quads (found {})",
        list.vertices.len()
    );
    assert_eq!(list.indices.len(), list.vertices.len() / 4 * 6);
}

#[test]
fn the_overlay_reports_the_player_not_the_camera() {
    let sim = create_test_sim();
    let font = FontData::default_font();
    let snapshot = snapshot();
    let state = UiState {
        snapshot: &snapshot,
        world: &sim.world,
        font: &font,
        fps: 60.0,
        frame_time_ms: 16.6,
        measured: true,
        screen_size: SCREEN,
    };
    let stats = debug_stats(&state);
    assert_eq!(stats.tick, 120);
    assert_eq!(stats.player_pos, Some(FEET.to_array()));
    assert_eq!(stats.camera_pos, [9.3, 1.74, 7.23]);
    let lines = oxel_app::ui::debug_lines(&stats);
    assert_eq!(lines[2], "POS:  12.00, 0.25, 7.00");
}

/// The menu's widget rects at 1080p (scale 2), as `draw_ui` lays them out.
const S: f32 = 2.0;
const MENU_X: f32 = (1920.0 - 280.0 * S) / 2.0;
const MENU_Y: f32 = (1080.0 - 320.0 * S) / 2.0;
const RESUME: [f32; 2] = [MENU_X + 12.0 * S + 10.0, MENU_Y + 36.0 * S + 10.0];
/// The list's first row.
const LIST_ROW0: [f32; 2] = [
    MENU_X + 12.0 * S + 20.0,
    MENU_Y + (36.0 + 34.0 + 18.0 + 8.0) * S,
];

#[test]
fn a_click_on_resume_closes_the_menu() {
    let sim = create_test_sim();
    let mut ui = UiContext::new();
    ui.set_interactive(true);
    let closed = frame(&mut ui, &sim, &[]);
    let open_len = closed.vertices.len();
    assert!(open_len > 300, "menu geometry ({open_len})");
    ui.on_cursor(RESUME[0], RESUME[1]);
    // Press and release land between two frames, as they do in play.
    frame(
        &mut ui,
        &sim,
        &[
            UiEvent::Button(MouseButton::Left, true),
            UiEvent::Button(MouseButton::Left, false),
        ],
    );
    assert!(!ui.is_interactive(), "Resume closes the menu");
}

#[test]
fn the_menu_list_follows_keys_clicks_and_the_wheel() {
    let sim = create_test_sim();
    let mut ui = UiContext::new();
    ui.set_interactive(true);
    frame(&mut ui, &sim, &[]);
    // Tab: Resume, then the list.
    frame(&mut ui, &sim, &[key(KeyCode::Tab)]);
    frame(&mut ui, &sim, &[key(KeyCode::Tab)]);
    assert_eq!(ui.focused_id(), Some(1002));
    for _ in 0..4 {
        frame(&mut ui, &sim, &[key(KeyCode::ArrowDown)]);
    }
    assert_eq!(*ui.memory(1002), 4, "Down moved the selection four places");
    assert!(ui.scroll_offset(1002) > 0, "the list scrolled to show it");
    // The wheel over the list scrolls it back to the top; a click on the
    // first row then picks the first place.
    ui.on_cursor(LIST_ROW0[0], LIST_ROW0[1]);
    ui.on_scroll(10.0);
    frame(&mut ui, &sim, &[]);
    assert_eq!(ui.scroll_offset(1002), 0);
    frame(
        &mut ui,
        &sim,
        &[
            UiEvent::Button(MouseButton::Left, true),
            UiEvent::Button(MouseButton::Left, false),
        ],
    );
    assert_eq!(*ui.memory(1002), 0);
    // Escape is the runner's to read: the context reports it once.
    ui.on_event(&key(KeyCode::Escape));
    assert!(ui.take_escape());
    assert!(!ui.take_escape());
}

#[test]
fn headless_display_renders_ui_and_matches_golden() {
    let dir = tempfile::tempdir().expect("tempdir");
    let args = ["--ticks", "60", "--shots", "60", "--display", "768x432"];
    headless(&args, &script("tour"), dir.path());

    let canvas = Image::read_png(&dir.path().join("shot-000060.png")).expect("read canvas shot");
    let display =
        Image::read_png(&dir.path().join("display-000060.png")).expect("read display capture");
    assert_eq!((canvas.width, canvas.height), (384, 216));
    assert_eq!((display.width, display.height), (768, 432));

    // The UI pass draws over the upscaled canvas.
    let diff = oxel_render::compare(&canvas.upscale(2), &display, 8).expect("same dimensions");
    assert!(
        diff.differing > 200,
        "UI pass must draw pixels on top of the upscaled canvas (found {} differing pixels)",
        diff.differing
    );

    // A missing golden fails; OXEL_BLESS writes it.
    let golden = manifest().join("tests/golden/ui-060.png");
    check_golden(&golden, &display, Tolerance::default()).expect("display matches golden");
}
