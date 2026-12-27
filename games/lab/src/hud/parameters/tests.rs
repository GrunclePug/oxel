use super::{
    super::tests::{Driver, Easel, SIZE, frame, keep, key, tap, texts},
    *,
};
use egui::{Event, PointerButton, Shape};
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

const POWER: &str = "boat/engine/total power";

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
    d.hud.menu.load(&mut d.game.desk, &what, &[], false);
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
    d.hud.menu.load(&mut d.game.desk, &what, &[], false);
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
    let json =
        r#"{"name":"last summer","values":{"boat/sail/area":12.0,"boat/engine/total power":1e9}}"#;
    std::fs::create_dir_all(&folder.0).unwrap();
    std::fs::write(folder.0.join("last summer.json"), json).unwrap();
    let mut d = open(&folder);
    words(&mut d, "last summer");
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

/// The power of one engine becomes that of both, and the menu names what is gone for good.
#[test]
fn a_configuration_of_an_older_version_says_what_is_gone() {
    let folder = Folder::new("older");
    let json = r#"{"name":"last summer","values":{"boat/engine/power":582500,"boat/hull/mass":5000,
        "boat/hull/gyration, roll":1.5,"boat/hull/gyration, pitch":3}}"#;
    std::fs::create_dir_all(&folder.0).unwrap();
    std::fs::write(folder.0.join("last summer.json"), json).unwrap();
    let mut d = open(&folder);
    words(&mut d, "last summer");
    press(&mut d, "Load");
    let said = d.hud.menu.said.as_ref().expect("a message");
    assert_eq!(
        said.text,
        "“last summer” is loaded. 3 settings are gone: gyration, pitch; gyration, roll; mass."
    );
    assert!(!said.good);
    run(&mut d, vec![]);
    assert_eq!(truth(&mut d, POWER), Value::Number(1.165e6));
}
/// More power than the game allows now is cut to the most, not refused.
#[test]
fn a_value_beyond_its_range_goes_to_the_end() {
    let folder = Folder::new("beyond");
    std::fs::create_dir_all(&folder.0).unwrap();
    let json = format!(r#"{{"name":"rocket","values":{{"{POWER}":12e6}}}}"#);
    std::fs::write(folder.0.join("rocket.json"), json).unwrap();
    let mut d = open(&folder);
    words(&mut d, "rocket");
    press(&mut d, "Load");
    let said = &d.hud.menu.said.as_ref().expect("a message").text;
    assert_eq!(
        said,
        "“rocket” is loaded. 1 went to the end of their range."
    );
    run(&mut d, vec![]);
    assert_eq!(truth(&mut d, POWER), Value::Number(10e6));
}
/// A line too long for the menu ends in dots, not in the middle of a letter.
#[test]
fn a_long_message_ends_in_dots() {
    let folder = Folder::new("dots");
    let mut d = open(&folder);
    for (text, dots) in [("Done.".to_owned(), false), ("Gone. ".repeat(40), true)] {
        d.hud.menu.said = Some(Said::new(&text, true));
        let out = frame(&mut d, vec![], SIZE);
        let line = out.shapes.iter().find_map(|s| match &s.shape {
            Shape::Text(line) if line.galley.text() == text => Some((
                line.galley.elided,
                s.clip_rect.contains_rect(line.visual_bounding_rect()),
            )),
            _ => None,
        });
        out.drop_without_applying_deltas();
        assert_eq!(line, Some((dots, true)));
    }
}
/// A script of an older version turns the boat up as far as it did.
#[test]
fn an_old_script_keeps_its_power() {
    let mut d = Driver::on("lake");
    let line = r#"{"tick":0,"set":{"boat/engine/power":582500,"boat/hull/mass":5000}}"#;
    let event = serde_json::from_str(line).unwrap();
    d.game.event(&mut d.field, &event).unwrap();
    run(&mut d, vec![]);
    assert_eq!(truth(&mut d, POWER), Value::Number(1.165e6));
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
    let mut easel = Easel::new(&mut d);
    for (name, tab, looks, chosen) in [
        ("tree", Tab::All, "", Some(3)),
        ("search", Tab::All, "engine speed", Some(1)),
        ("sound", Tab::All, "sound", Some(2)),
        ("changed", Tab::Changed, "", None),
        ("configurations", Tab::Saved, "", Some(0)),
    ] {
        let menu = &mut d.hud.menu;
        (menu.words, menu.tab, menu.stale) = (looks.into(), tab, true);
        (menu.chosen, menu.compared) = (chosen, Some(second.clone()));
        easel.draw(&mut d);
        let pixels = easel.draw(&mut d);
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
        keep(&format!("parameters-{name}"), pixels);
    }
}

#[test]
fn the_look_of_the_hall_is_found_and_turned() {
    let folder = Folder::new("hall");
    let mut d = open(&folder);
    const GLOW: &str = "hall/outline glow";
    d.hud.menu.search("outline glow");
    run(&mut d, vec![]);
    assert!(shows(&mut d, "Outline glow"));
    d.game.desk.set(GLOW, Value::Number(3.));
    run(&mut d, vec![]);
    assert_eq!(value(&d, GLOW), Value::Number(3.));
    assert_eq!(d.game.desk.hall.outline_glow, 3.);
}
/// It rains by hand under any sky, on other maps too, and a configuration holds it.
#[test]
fn the_weather_is_found_turned_saved_and_added() {
    let folder = Folder::new("weather");
    let mut d = open(&folder);
    d.hud.menu.search("rain");
    run(&mut d, vec![]);
    assert!(shows(&mut d, "Rain") && shows(&mut d, "mm/h"));
    d.hud.menu.search("slow motion");
    run(&mut d, vec![]);
    assert!(shows(&mut d, "Slow motion"));
    let Value::Number(cold) = value(&d, "weather/air temperature") else {
        panic!("a temperature is a number")
    };
    assert!((cold - 273.15 - d.game.desk.map.temperature).abs() < 1e-9);
    let boat = Order::Set(POWER.into(), Value::Number(4e5));
    ask(&mut d, boat);
    let desk = &mut d.game.desk;
    // Whoever turns the clock wants to see it, and the same hour later is another sky.
    let noon = Value::Number(12. * 3600.);
    desk.set("weather/time of day", noon.clone());
    let first = desk.passes().expect("a sky of its own");
    assert_eq!((first.day, first.hour), (desk.map.climate.day, 12.));
    desk.set("weather/speed of time", Value::Number(60.));
    let faster = desk.passes().unwrap();
    assert_eq!((faster.turn, faster.pace), (first.turn, 60.));
    desk.set("weather/time of day", noon);
    assert!(desk.passes().unwrap().turn > first.turn);
    let storm = 40. / 3.6e6;
    desk.set("weather/rain", Value::Number(storm));
    assert!(desk.passes().is_none(), "a sky of its own takes no orders");
    run(&mut d, vec![]);
    run(&mut d, vec![]);
    // Over the divide it falls as snow.
    assert_eq!(value(&d, "weather/passes"), Value::Switch(false));
    assert_eq!(value(&d, "weather/rain"), Value::Number(storm));
    let falls = d.field.world.falling();
    assert!(
        (falls.rain + falls.snow - 1000. * storm).abs() < 1e-9,
        "{falls:?}"
    );

    // Only the storm, on top of what else was turned, and it ends the sky that passes.
    d.game.desk.set("weather/passes", Value::Switch(true));
    d.game.desk.set("weather/tide", Value::Switch(true));
    assert!(d.game.desk.passes().is_some());
    run(&mut d, vec![]);
    run(&mut d, vec![]);
    assert_eq!(value(&d, "weather/passes"), Value::Switch(true));
    let one = |path: &str, x| [(path.to_owned(), Value::Number(x))].into();
    let what = Configuration {
        name: "Gale".into(),
        values: one("weather/wind speed", 30.),
        ..Configuration::default()
    };
    d.hud.menu.load(&mut d.game.desk, &what, &[], true);
    run(&mut d, vec![]);
    run(&mut d, vec![]);
    let weather = &d.game.desk.weather;
    assert_eq!((weather.wind, weather.rain), (30., storm));
    assert!(!weather.passes && weather.tide);
    assert_eq!(value(&d, "weather/wind speed"), Value::Number(30.));
    assert_eq!(d.field.world.wind().speed, 30.);
    assert_eq!(truth(&mut d, POWER), Value::Number(4e5));
    // Another map has its own air, and the storm goes along.
    let lake = crate::maps::find("lake").unwrap();
    d.game.arrive((lake, &lake.sites[0]));
    let desk = &d.game.desk;
    assert_eq!(desk.celsius(), lake.temperature);
    assert_eq!((desk.weather.wind, desk.weather.rain), (30., storm));
    // Loaded for good it leaves nothing else.
    d.hud.menu.load(&mut d.game.desk, &what, &[], false);
    run(&mut d, vec![]);
    run(&mut d, vec![]);
    let weather = &d.game.desk.weather;
    assert_eq!((weather.wind, weather.rain), (30., 0.));
    assert_ne!(truth(&mut d, POWER), Value::Number(4e5));
}

#[test]
fn a_temperature_goes_in_whole_degrees() {
    let folder = Folder::new("degrees");
    let mut d = open(&folder);
    let desk = &mut d.game.desk;
    desk.set("weather/air temperature", Value::Number(273.15 + 20.4));
    run(&mut d, vec![]);
    let row = |d: &Driver| {
        let rows = &d.hud.menu.board.rows;
        rows.iter()
            .position(|r| r.path == "weather/air temperature")
            .unwrap()
    };
    let i = row(&d);
    d.hud.menu.step(&mut d.game.desk, i, 1.);
    assert_eq!(d.game.desk.celsius(), 21.);
}
/// The clock goes on, and the line does not.
#[test]
fn the_same_hour_typed_again_begins_the_day_again() {
    let folder = Folder::new("hour");
    let mut d = open(&folder);
    let path = "weather/time of day";
    d.game.desk.set(path, Value::Number(14. * 3600.));
    run(&mut d, vec![]);
    let before = d.game.desk.passes().unwrap().turn;
    d.hud.menu.typing = Some(Typing {
        path: path.into(),
        words: "14.0".into(),
        was: "14".into(),
    });
    d.hud.menu.finish(&mut d.game.desk);
    assert!(d.game.desk.passes().unwrap().turn > before);
}
/// A script may say what the weather by hand is while another one passes.
#[test]
fn scripts_and_configurations_have_the_last_word_about_the_sky() {
    let mut d = Driver::on("divide");
    let event = |d: &mut Driver, json: serde_json::Value| {
        let event = serde_json::from_value(json).unwrap();
        d.game.event(&mut d.field, &event).unwrap();
    };
    event(
        &mut d,
        serde_json::json!({"tick": 0, "sky": {"hour": 6.0, "pace": 60.0}}),
    );
    let sky = d.game.desk.passes().expect("a sky that passes");
    event(
        &mut d,
        serde_json::json!({"tick": 1, "wind": 10.0, "windTowards": 7.0, "rain": 5.0}),
    );
    assert_eq!(d.game.desk.passes(), Some(sky));
    event(&mut d, serde_json::json!({"tick": 2, "skyPace": 2.0}));
    assert_eq!(d.game.desk.passes().unwrap().pace, 2.);
    event(&mut d, serde_json::json!({"tick": 3, "sky": null}));
    let wind = d.game.desk.wind();
    assert!(d.game.desk.passes().is_none() && wind.speed == 10.);
    assert!((wind.towards - (7. - std::f64::consts::TAU)).abs() < 1e-9);
    let what = Configuration {
        name: "Both".into(),
        values: [
            ("weather/passes".to_owned(), Value::Switch(true)),
            ("weather/rain".to_owned(), Value::Number(1e-6)),
        ]
        .into(),
        ..Configuration::default()
    };
    for order in [Order::Add(what.clone()), Order::Load(what)] {
        d.game.desk.set("weather/passes", Value::Switch(false));
        assert_eq!(d.game.desk.turn(order), []);
        assert!(d.game.desk.passes().is_some());
    }
}

#[test]
fn the_player_can_pin_off_on_one_site_and_save_all_three_layers() {
    let folder = Folder::new("layers");
    let mut d = open(&folder);
    let path = "features/clouds";
    words(&mut d, "features clouds");
    press(&mut d, "Off");
    assert!(!d.field.report.features.clouds);
    press(&mut d, "World");
    assert_eq!(d.hud.menu.layer, Layer::World);
    // The other “On” is the read-only default, to the right of the button.
    let on = texts(&mut d, SIZE)
        .into_iter()
        .filter(|(text, _)| text == "On")
        .min_by(|a, b| a.1.left().total_cmp(&b.1.left()))
        .unwrap();
    click(&mut d, on.1.center());
    assert!(d.field.report.features.clouds);
    press(&mut d, "Scene");
    press(&mut d, "Off");
    assert!(!d.field.report.features.clouds);
    d.hud.menu.name = "Clouds by place".into();
    d.hud.menu.save();
    let what = folder.shelf().all[0].what.clone();
    let mut d = open(&folder);
    d.hud.menu.load(&mut d.game.desk, &what, &[], false);
    run(&mut d, vec![]);
    run(&mut d, vec![]);
    assert_eq!(truth(&mut d, path), Value::Switch(false));
    let map = d.game.desk.map;
    let site = d.game.desk.site;
    let away = map.sites.iter().find(|s| **s != *site).unwrap();
    let grounds = crate::maps::find("grounds").unwrap();
    for (world, scene, expected) in [
        (map, away, true),
        (grounds, &grounds.sites[0], false),
        (map, site, false),
    ] {
        d.game.desk.reset = Some((world, scene));
        run(&mut d, vec![]);
        run(&mut d, vec![]);
        assert_eq!(truth(&mut d, path), Value::Switch(expected));
    }
    d.hud.menu.layer = Layer::Scene;
    d.hud.menu.reset(&mut d.game.desk, path);
    run(&mut d, vec![]);
    assert!(d.field.report.features.clouds);
}

#[test]
fn water_detail_follows_the_saved_game_world_and_scene() {
    use oxel_ground::WaterDetail::{Off, Shallow, Surf};
    let folder = Folder::new("water");
    let mut d = open(&folder);
    let path = "features/water/detail";
    words(&mut d, "features water detail");
    let next = |d: &mut Driver| {
        let i = d
            .hud
            .menu
            .board
            .rows
            .iter()
            .position(|row| row.path == path)
            .unwrap();
        d.hud.menu.step(&mut d.game.desk, i, 1.);
        run(d, vec![]);
        run(d, vec![]);
    };
    assert_eq!(value(&d, path), Value::Choice("surf"));
    next(&mut d);
    assert_eq!(d.field.world.water().detail, Off);
    assert!(
        !d.field
            .world
            .graph()
            .systems()
            .iter()
            .any(|s| s.name == "water")
    );
    press(&mut d, "World");
    next(&mut d);
    assert_eq!(d.field.world.water().detail, Shallow);
    press(&mut d, "Scene");
    next(&mut d);
    assert_eq!(d.field.world.water().detail, Surf);
    d.hud.menu.name = "Water by place".into();
    d.hud.menu.save();
    let saved = folder.shelf().all[0].what.clone();
    let mut d = open(&folder);
    d.hud.menu.load(&mut d.game.desk, &saved, &[], false);
    run(&mut d, vec![]);
    run(&mut d, vec![]);
    let map = d.game.desk.map;
    let site = d.game.desk.site;
    let away = map.sites.iter().find(|s| **s != *site).unwrap();
    let grounds = crate::maps::find("grounds").unwrap();
    for (world, scene, expected) in [
        (map, away, Shallow),
        (grounds, &grounds.sites[0], Off),
        (map, site, Surf),
    ] {
        d.game.desk.reset = Some((world, scene));
        run(&mut d, vec![]);
        run(&mut d, vec![]);
        assert_eq!(d.field.world.water().detail, expected);
    }
}

#[test]
fn preparing_rays_is_visible_only_until_ready_or_cancelled() {
    let folder = Folder::new("preparing");
    let mut d = open(&folder);
    d.hud.menu.search("ray traced light");
    run(&mut d, vec![]);
    press(&mut d, "On");
    d.game.desk.learns = true;
    assert!(shows(&mut d, "Preparing…"));
    d.game.desk.learns = false;
    assert!(!shows(&mut d, "Preparing…"));
    d.game.desk.learns = true;
    ask(
        &mut d,
        Order::Set("drawing/ray traced light".into(), Value::Switch(false)),
    );
    assert!(!shows(&mut d, "Preparing…"));
}

#[test]
fn quality_is_a_set_of_edits_and_never_opts_in_to_rays() {
    let folder = Folder::new("presets");
    let mut d = open(&folder);
    press(&mut d, "Scene");
    for (i, name) in crate::drive::DETAIL.into_iter().enumerate() {
        press(&mut d, name);
        let desk = &d.game.desk;
        assert_eq!(desk.drawing.quality, i as u8);
        assert!(!desk.drawing.rays);
        assert_eq!(d.field.report.features.clouds, i >= 1);
        assert_eq!(d.field.report.features.undergrowth, i >= 2);
        assert!(d.field.report.features.coats);
    }
    let desk = &mut d.game.desk;
    let rays = "drawing/ray traced light";
    assert!(
        desk.turn_at(Layer::World, Order::Set(rays.into(), Value::Switch(true)))
            .is_empty()
    );
    assert!(desk.drawing.rays);
    assert_eq!(desk.picture.bounce, 1);
    assert!(desk.picture.reuse && desk.picture.filter);
    assert!(d.hud.menu.board.rows.iter().any(|row| row.path == rays));
    assert!(!d.hud.menu.board.rows.iter().any(|row| matches!(
        row.path.as_str(),
        "picture/bounce samples" | "picture/reuse bounce" | "picture/filter bounce"
    )));
    desk.preset(0, Layer::Scene);
    assert!(desk.drawing.rays);
    let grounds = crate::maps::find("grounds").unwrap();
    d.game.arrive((grounds, &grounds.sites[0]));
    assert!(!d.game.desk.drawing.rays);
    assert_eq!(d.game.desk.drawing.quality, 2);
}

#[test]
fn sound_is_searchable_and_follows_the_player() {
    let folder = Folder::new("sound");
    let mut d = open(&folder);
    d.hud.menu.search("sound");
    run(&mut d, vec![]);
    assert!(shows(&mut d, "Volume") && shows(&mut d, "Mute"));
    d.hud.menu.search("loud mute");
    run(&mut d, vec![]);
    assert!(shows(&mut d, "Volume"));
    for (path, value) in [
        ("sound/mute", Value::Switch(true)),
        ("sound/volume", Value::Number(0.25)),
        ("sound/deeper in slow motion", Value::Switch(false)),
    ] {
        assert!(crate::tuning::personal(path));
        ask(&mut d, Order::Set(path.into(), value));
    }
    let settings = d.game.desk.comfort.sound;
    assert!(settings.mute && !settings.deepen && settings.enabled);
    assert_eq!(settings.volume, 0.25);
}
