use super::{
    super::tests::{Driver, SIZE, key, tap},
    *,
};
use crate::display::Display;
use egui::{Event, FullOutput, PointerButton, RawInput, Shape};
use oxel_ground_render::{Gpu, offscreen};
use std::path::PathBuf;

/// A folder that is gone after the test.
struct Folder(PathBuf);
impl Folder {
    fn new(name: &str) -> Self {
        let name = format!("oxel-lab-menu-{name}-{}", std::process::id());
        let dir = std::env::temp_dir().join(name);
        let _ = std::fs::remove_dir_all(&dir);
        Self(dir)
    }
    fn shelf(&self) -> Shelf {
        let mut shelf = Shelf::at(Some(self.0.clone()));
        shelf.read();
        shelf
    }
}
impl Drop for Folder {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}
fn open(folder: &Folder) -> Driver {
    let mut d = Driver::on("lake");
    d.hud.menu.shelf = Some(folder.shelf());
    run(&mut d, tap(Key::F2));
    run(&mut d, vec![]);
    d
}
/// One frame and one tick, and what the next frame sees of it.
fn run(d: &mut Driver, events: Vec<Event>) {
    d.input(events);
    d.advance();
    d.show();
}
fn words(d: &mut Driver, text: &str) {
    run(d, vec![Event::Text(text.into())]);
    run(d, vec![]);
}
fn value(d: &Driver, path: &str) -> Value {
    let rows = &d.hud.menu.board.rows;
    rows.iter()
        .find(|r| r.path == path)
        .expect("a parameter")
        .now
}
/// As a click in the menu asks for it.
fn ask(d: &mut Driver, order: Order) {
    assert_eq!(d.game.desk.turn(order), []);
}
/// As the world has it, whatever the menu shows.
fn truth(d: &mut Driver, path: &str) -> Value {
    let mut board = Board::default();
    board.read(&mut d.field);
    let row = board.rows.iter().find(|r| r.path == path);
    row.expect("a parameter of the world").now
}
fn frame(d: &mut Driver, events: Vec<Event>, size: [u32; 2]) -> FullOutput {
    let raw = RawInput {
        screen_rect: Some(bounds(0., 0., size[0] as f32, size[1] as f32)),
        events,
        focused: true,
        ..Default::default()
    };
    d.ctx
        .run_ui(raw, |ui| d.hud.draw(ui, &mut d.game, Some(1. / 60.)))
}
/// Every text that can be read, and where.
fn texts(d: &mut Driver, size: [u32; 2]) -> Vec<(String, Rect)> {
    let out = frame(d, vec![], size);
    let screen = bounds(0., 0., size[0] as f32, size[1] as f32);
    let mut all = vec![];
    for s in &out.shapes {
        if let Shape::Text(line) = &s.shape {
            let seen = line.visual_bounding_rect().intersect(s.clip_rect);
            if seen.is_positive() && screen.expand(0.5).contains_rect(seen) {
                all.push((line.galley.text().to_owned(), seen));
            }
        }
    }
    out.drop_without_applying_deltas();
    all
}
fn click(d: &mut Driver, at: Pos2) {
    run(d, vec![Event::PointerMoved(at)]);
    for pressed in [true, false] {
        let button = Event::PointerButton {
            pos: at,
            button: PointerButton::Primary,
            pressed,
            modifiers: Modifiers::NONE,
        };
        run(d, vec![button]);
    }
    run(d, vec![]);
}
fn press(d: &mut Driver, caption: &str) {
    let all = texts(d, SIZE);
    let found = all.iter().rfind(|(text, _)| text == caption);
    let at = found
        .unwrap_or_else(|| panic!("no {caption:?} in {all:?}"))
        .1;
    click(d, at.center());
}

const POWER: &str = "boat/engine/power";

/// The player opens the menu, types what they look for and ten times the power, without
/// a mouse, while they sit in the pickup. The engine in the world has it a tick later.
#[test]
fn ten_times_the_power_of_the_boat_by_keyboard_alone() {
    let folder = Folder::new("power");
    let mut d = open(&folder);
    let Value::Number(made) = truth(&mut d, POWER) else {
        panic!("the power is a number")
    };
    words(&mut d, "boat power");
    for keys in [tap(Key::Enter), tap(Key::Enter), vec![]] {
        run(&mut d, keys);
    }
    words(&mut d, "*10");
    run(&mut d, tap(Key::Enter));
    run(&mut d, vec![]);
    assert_eq!(truth(&mut d, POWER), Value::Number(10. * made));
    assert_eq!(value(&d, POWER), Value::Number(10. * made));
    // It holds on another map, and Delete takes it back.
    let map = crate::maps::find("divide").unwrap();
    d.game.desk.reset = Some((map, &map.sites[0]));
    run(&mut d, vec![]);
    assert_eq!(truth(&mut d, POWER), Value::Number(10. * made));
    run(&mut d, tap(Key::Delete));
    run(&mut d, vec![]);
    assert_eq!(truth(&mut d, POWER), Value::Number(made));
}

/// Letters are for the search while somebody writes in it, and steer again as soon as
/// they do not. The arrows are for the menu while one of its lines is chosen.
#[test]
fn the_keys_drive_unless_the_menu_needs_them() {
    let folder = Folder::new("keys");
    let mut d = open(&folder);
    let hold = |k| vec![key(k, k, true, Modifiers::NONE)];
    let free = |k| vec![key(k, k, false, Modifiers::NONE)];
    run(&mut d, hold(Key::W));
    assert_eq!(d.game.desk.control.throttle, 0., "typing W drives off");
    run(&mut d, free(Key::W));
    words(&mut d, "boat");
    run(&mut d, tap(Key::ArrowDown));
    let first = d.hud.menu.chosen.expect("a line");
    run(&mut d, hold(Key::ArrowDown));
    assert_eq!(d.game.desk.control.throttle, 0., "an arrow drives off");
    assert!(d.hud.menu.chosen > Some(first));
    run(&mut d, free(Key::ArrowDown));
    run(&mut d, hold(Key::W));
    assert_eq!(d.game.desk.control.throttle, 1., "W does not drive");
    run(&mut d, free(Key::W));
    // A click on the land gives all keys back, and the menu stays.
    click(&mut d, pos2(300., 500.));
    run(&mut d, hold(Key::ArrowUp));
    assert_eq!(d.game.desk.control.throttle, 1.);
    assert_eq!(d.hud.panel, Some(Panel::Parameters));
}

/// One escape at a time: out of the number, out of the search, and out of the menu.
#[test]
fn escape_leaves_one_thing_at_a_time() {
    let folder = Folder::new("escape");
    let mut d = open(&folder);
    words(&mut d, "power");
    for keys in [tap(Key::Enter), tap(Key::Enter), vec![]] {
        run(&mut d, keys);
    }
    assert!(d.hud.menu.typing.is_some());
    run(&mut d, tap(Key::Escape));
    assert!(d.hud.menu.typing.is_none() && !d.hud.menu.words.is_empty());
    run(&mut d, tap(Key::Escape));
    assert!(d.hud.menu.words.is_empty() && d.hud.panel.is_some());
    run(&mut d, tap(Key::Escape));
    assert_eq!(d.hud.panel, None);
    run(&mut d, vec![]);
    assert!(!d.game.desk.tuning);
}

#[test]
fn a_configuration_is_saved_and_loaded_after_a_restart() {
    let folder = Folder::new("saved");
    let mut d = open(&folder);
    ask(&mut d, Order::Set(POWER.into(), Value::Number(550e3)));
    run(&mut d, vec![]);
    run(&mut d, vec![]);
    press(&mut d, "Configurations  0");
    press(&mut d, "Name for what stands now");
    words(&mut d, "Strong boat");
    run(&mut d, tap(Key::Enter));
    let shelf = folder.shelf();
    let held: Vec<_> = shelf.all[0].what.values.keys().map(|k| &**k).collect();
    assert_eq!((shelf.all.len(), held), (1, vec![POWER]));

    let mut d = open(&folder);
    assert_ne!(truth(&mut d, POWER), Value::Number(550e3));
    let quick = Order::Set("camera/mouse speed".into(), Value::Number(2.));
    ask(&mut d, quick);
    // The same search finds it.
    words(&mut d, "strong");
    press(&mut d, "Load");
    assert_eq!(truth(&mut d, POWER), Value::Number(550e3));
    assert_eq!(d.game.desk.comfort.camera.turns, 2.);
    press(&mut d, "Undo");
    assert_ne!(truth(&mut d, POWER), Value::Number(550e3));
    assert_eq!(d.game.desk.comfort.camera.turns, 2.);
}
/// One of the picture, two of the player's hand and one of the world go the same way.
#[test]
fn every_kind_is_turned_reset_saved_and_loaded() {
    let folder = Folder::new("kinds");
    let mut d = open(&folder);
    let all = [
        ("picture/finish/contrast", 2.),
        ("camera/mouse speed", 3.),
        ("interface/width", 4.),
        (POWER, 550e3),
    ];
    let made = all.map(|(path, _)| value(&d, path));
    let turned = all.map(|(_, x)| Value::Number(x));
    let row = |d: &Driver, path: &str| {
        let rows = &d.hud.menu.board.rows;
        rows.iter().position(|r| r.path == path).unwrap()
    };
    let turn = |d: &mut Driver| {
        for (path, x) in all {
            let k = row(d, path);
            d.hud.menu.set(&mut d.game.desk, k, Value::Number(x));
        }
        run(d, vec![]);
        run(d, vec![]);
    };
    // As the menu shows them, and as the game has them.
    let holds = |d: &mut Driver, wanted: [Value; 4]| {
        assert_eq!(all.map(|(path, _)| value(d, path)), wanted);
        let desk = &d.game.desk;
        let window = [
            desk.picture.finish.contrast,
            desk.comfort.camera.turns,
            desk.comfort.interface.spread,
        ];
        assert_eq!(window.map(Value::Number), wanted[..3]);
        assert_eq!(truth(d, POWER), wanted[3]);
    };
    turn(&mut d);
    holds(&mut d, turned);
    for (path, _) in all {
        d.hud.menu.reset(&mut d.game.desk, path);
    }
    run(&mut d, vec![]);
    run(&mut d, vec![]);
    holds(&mut d, made);

    turn(&mut d);
    d.hud.menu.name = "All four".into();
    d.hud.menu.save();
    let what = folder.shelf().all[0].what.clone();
    assert_eq!(what.values.len(), 4);
    let mut d = open(&folder);
    d.hud.menu.load(&mut d.game.desk, &what);
    assert!(d.hud.menu.said.as_ref().unwrap().good);
    run(&mut d, vec![]);
    run(&mut d, vec![]);
    holds(&mut d, turned);
    press(&mut d, "Undo");
    run(&mut d, vec![]);
    holds(&mut d, made);
    // Back and forth in one go.
    turn(&mut d);
    press(&mut d, "All to their defaults");
    run(&mut d, vec![]);
    holds(&mut d, made);
    press(&mut d, "Undo");
    run(&mut d, vec![]);
    holds(&mut d, turned);
}
fn shows(d: &mut Driver, caption: &str) -> bool {
    texts(d, SIZE).iter().any(|(text, _)| text == caption)
}
/// The way back is of what was done last, and of nothing before it.
#[test]
fn only_the_last_thing_can_be_undone() {
    let folder = Folder::new("undo");
    let mut d = open(&folder);
    for name in ["One", "Two"] {
        d.hud.menu.name = name.into();
        d.hud.menu.save();
    }
    words(&mut d, "one");
    press(&mut d, "Load");
    assert!(shows(&mut d, "Undo"));
    press(&mut d, "Delete");
    press(&mut d, "Really?");
    assert_eq!(folder.shelf().all.len(), 1);
    assert!(!shows(&mut d, "Undo"));
}
/// Another one takes its place in the list between the two clicks.
#[test]
fn only_the_one_that_was_asked_about_is_deleted() {
    let folder = Folder::new("doomed");
    let mut d = open(&folder);
    let save = |d: &mut Driver, name: &str| {
        d.hud.menu.name = name.into();
        d.hud.menu.save();
        run(d, vec![]);
    };
    save(&mut d, "B");
    press(&mut d, "Configurations  1");
    press(&mut d, "Compare");
    press(&mut d, "Delete");
    save(&mut d, "A");
    press(&mut d, "Really?");
    let left = folder.shelf().all;
    assert_eq!((left.len(), &*left[0].what.name), (1, "A"));
    assert!(!shows(&mut d, "Really?"));
}
/// Nothing is known of a world that is still being made. So nothing is written over.
#[test]
fn no_empty_world_is_saved_over_a_configuration() {
    let folder = Folder::new("early");
    let mut d = open(&folder);
    ask(&mut d, Order::Set(POWER.into(), Value::Number(550e3)));
    run(&mut d, vec![]);
    run(&mut d, vec![]);
    d.hud.menu.name = "Mine".into();
    d.hud.menu.save();
    d.hud.menu.world = None;
    d.hud.menu.save();
    assert!(!d.hud.menu.said.as_ref().unwrap().good);
    let what = folder.shelf().all[0].what.clone();
    d.hud.menu.load(&mut d.game.desk, &what);
    assert!(d.game.desk.turns.is_empty());
    assert_eq!(what.values.len(), 1);
}
/// A look at a value does not round it, and one that goes out of sight is taken.
#[test]
fn a_value_is_taken_when_it_was_typed_and_only_then() {
    let folder = Folder::new("typed");
    let mut d = open(&folder);
    let fine = 123_456.7;
    ask(&mut d, Order::Set(POWER.into(), Value::Number(fine)));
    run(&mut d, vec![]);
    words(&mut d, "boat power");
    for keys in [tap(Key::Enter), tap(Key::Enter), vec![], tap(Key::Enter)] {
        run(&mut d, keys);
    }
    run(&mut d, vec![]);
    assert!(d.hud.menu.typing.is_none());
    assert_eq!(truth(&mut d, POWER), Value::Number(fine));

    for keys in [tap(Key::Enter), vec![]] {
        run(&mut d, keys);
    }
    words(&mut d, "300");
    press(&mut d, "Configurations  0");
    run(&mut d, vec![]);
    assert!(d.hud.menu.typing.is_none());
    assert_eq!(truth(&mut d, POWER), Value::Number(300e3));
}
/// The window has those, so the menu sees them at once, whoever turned them.
#[test]
fn what_the_player_likes_is_shown_as_it_is() {
    let folder = Folder::new("likes");
    let mut d = open(&folder);
    let step = "camera/zoom step";
    words(&mut d, "zoom step");
    for k in [Key::Enter, Key::ArrowRight, Key::ArrowRight] {
        run(&mut d, tap(k));
    }
    assert_eq!(
        value(&d, step),
        Value::Number(d.game.desk.comfort.camera.zooms)
    );
    assert!(d.game.desk.comfort.camera.zooms > 1.);
    run(&mut d, tap(Key::Delete));
    run(&mut d, vec![]);
    assert_eq!(value(&d, step), Value::Number(1.));
    let order = Order::Set("interface/size".into(), Value::Number(1.5));
    assert_eq!(d.game.desk.turn(order), []);
    run(&mut d, vec![]);
    assert_eq!(value(&d, "interface/size"), Value::Number(1.5));
}
#[test]
fn a_configuration_of_another_game_says_what_is_missing() {
    let folder = Folder::new("missing");
    let json = r#"{"name":"old","values":{"boat/sail/area":12.0,"boat/engine/power":1e9}}"#;
    std::fs::create_dir_all(&folder.0).unwrap();
    std::fs::write(folder.0.join("old.json"), json).unwrap();
    let mut d = open(&folder);
    words(&mut d, "old");
    press(&mut d, "Load");
    let said = d.hud.menu.said.as_ref().expect("a message");
    assert!(
        !said.good && said.text.contains("boat/sail/area"),
        "{said:?}"
    );
    let row = d.hud.menu.board.rows.iter().find(|r| r.path == POWER);
    let most = row.unwrap().spec.range[1];
    assert_eq!(truth(&mut d, POWER), Value::Number(most));
}

/// Nothing in the menu lies on anything else or sticks out, in any of its states.
#[test]
fn every_text_of_the_menu_has_its_own_room() {
    let folder = Folder::new("room");
    let mut d = open(&folder);
    ask(&mut d, Order::Set(POWER.into(), Value::Number(2e6)));
    run(&mut d, vec![]);
    run(&mut d, vec![]);
    d.hud.menu.name = "A configuration with quite a long name".into();
    d.hud.menu.save();
    let saved = folder.shelf().all[0].file.clone();
    let groups = d.hud.menu.board.rows.iter().map(|r| group(&r.path));
    d.hud.menu.open = groups
        .flat_map(|g| [g.to_owned(), g.split('/').next().unwrap().to_owned()])
        .collect();
    for size in [[1440, 900], [1280, 720], [640, 400], [5120, 1440]] {
        for (tab, looks) in [
            (Tab::All, ""),
            (Tab::All, "engine"),
            (Tab::All, "nothing has this name"),
            (Tab::Changed, ""),
            (Tab::Saved, ""),
        ] {
            d.hud.menu.words = looks.into();
            (d.hud.menu.tab, d.hud.menu.stale) = (tab, true);
            d.hud.menu.compared = Some(saved.clone());
            d.hud.menu.said = (tab == Tab::Changed).then(|| Said::new("Something was done.", true));
            texts(&mut d, size);
            let mut all = texts(&mut d, size);
            let title = all.iter().rfind(|(t, _)| t == "Parameters").unwrap().1;
            // The menu alone, as wide as it is.
            let left = title.left() - 1.;
            let right = left + 500_f32.min(size[0] as f32 - 16.);
            let end = size[1] as f32 - if size[1] < 510 { 8. } else { 101. };
            let menu = Rect::from_min_max(pos2(left, title.top() - 1.), pos2(right, end));
            all.retain(|(_, r)| r.intersects(menu));
            assert!(all.len() > 6, "{all:?}");
            for (i, (a, r)) in all.iter().enumerate() {
                assert!(menu.contains_rect(*r), "{a:?} sticks out at {size:?}");
                for (b, s) in &all[..i] {
                    let both = r.shrink(1.).intersect(s.shrink(1.));
                    assert!(
                        !both.is_positive(),
                        "{a:?} lies on {b:?} at {size:?} in {tab:?}, {looks:?}"
                    );
                }
            }
        }
    }
}

/// Draws the menu in its states. With `OXEL_PICTURES` set to a folder it leaves them there.
#[test]
fn a_picture_of_the_menu() {
    let folder = Folder::new("picture");
    let mut d = open(&folder);
    for (path, x) in [
        (POWER, 550e3),
        ("boat/propeller/blades", 5.),
        ("camera/mouse speed", 1.4),
    ] {
        ask(&mut d, Order::Set(path.into(), Value::Number(x)));
    }
    run(&mut d, vec![]);
    run(&mut d, vec![]);
    for name in ["Five times the power", "Calm evening"] {
        d.hud.menu.name = name.into();
        d.hud.menu.save();
    }
    d.hud.menu.said = None;
    d.hud.menu.open = ["boat", "boat/engine", "boat/propeller", "camera"]
        .map(str::to_owned)
        .into();
    let second = folder.shelf().all[1].file.clone();
    let gpu = Gpu::new(&wgpu::Instance::default(), None)
        .expect("a graphics driver, which may be Mesa's lavapipe");
    let target = offscreen(&gpu.device, SIZE);
    let mut display = Display::new(&gpu, target.format());
    d.ctx = display.ctx.clone();
    let mut draw = |d: &mut Driver| {
        let out = frame(d, vec![], SIZE);
        let view = target.create_view(&Default::default());
        let mut encoder = gpu.device.create_command_encoder(&Default::default());
        // Land in the sun, so that the edge of the panel shows.
        let clear = wgpu::Color {
            r: 0.52,
            g: 0.46,
            b: 0.36,
            a: 1.,
        };
        drop(encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
            color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                view: &view,
                resolve_target: None,
                depth_slice: None,
                ops: wgpu::Operations {
                    load: wgpu::LoadOp::Clear(clear),
                    store: wgpu::StoreOp::Store,
                },
            })],
            ..Default::default()
        }));
        display.paint(&gpu, encoder, &view, SIZE, out);
        gpu.read_pixels(&target).unwrap()
    };
    for (name, tab, looks, chosen) in [
        ("tree", Tab::All, "", Some(3)),
        ("search", Tab::All, "engine speed", Some(1)),
        ("changed", Tab::Changed, "", None),
        ("configurations", Tab::Saved, "", Some(0)),
    ] {
        let menu = &mut d.hud.menu;
        (menu.words, menu.tab, menu.stale) = (looks.into(), tab, true);
        (menu.chosen, menu.compared) = (chosen, Some(second.clone()));
        draw(&mut d);
        let pixels = draw(&mut d);
        // Amber says what was changed, and the panel is dark.
        let near = |p: &[u8], c: Color| (0..3).all(|i| p[i].abs_diff(c.to_array()[i]) < 6);
        let inside = |i: usize| {
            let at = pos2((i % SIZE[0] as usize) as f32, (i / SIZE[0] as usize) as f32);
            bounds(925., 80., 490., 710.).contains(at)
        };
        let menu = || pixels.chunks(4).enumerate().filter(|(i, _)| inside(*i));
        let amber = menu().filter(|(_, p)| near(p, AMBER)).count();
        let dark = menu().filter(|(_, p)| near(p, INK)).count();
        assert!(amber > 200 && dark > 100_000, "{name}: {amber} and {dark}");
        if let Some(dir) = std::env::var_os("OXEL_PICTURES") {
            let file = PathBuf::from(dir).join(format!("parameters-{name}.png"));
            let picture = image::RgbaImage::from_raw(SIZE[0], SIZE[1], pixels).unwrap();
            picture.save(file).unwrap();
        }
    }
}
