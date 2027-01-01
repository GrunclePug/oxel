use super::*;
use crate::{display::Display, drive::STEP, field::Field, options::Options};
use clap::Parser;
use egui::{Event, FullOutput, Modifiers, PointerButton, RawInput, Shape};
use oxel_ground::{
    Controls,
    systems::{clock::Simulation, params::Configuration},
};
use oxel_ground_render::{Gpu, offscreen};
use std::path::PathBuf;

pub(super) struct Driver {
    pub ctx: Context,
    pub hud: Hud,
    pub game: Game,
    pub field: Field,
    time: f64,
}
pub(super) const SIZE: [u32; 2] = [1440, 900];
pub(super) fn key(logical: Key, physical: Key, pressed: bool, modifiers: Modifiers) -> Event {
    Event::Key {
        key: logical,
        physical_key: Some(physical),
        pressed,
        repeat: false,
        modifiers,
    }
}
pub(super) fn tap(k: Key) -> Vec<Event> {
    [true, false]
        .map(|pressed| key(k, k, pressed, Modifiers::default()))
        .to_vec()
}
fn mouse(down: bool) -> Event {
    Event::PointerButton {
        pos: pos2(1080., 550.),
        button: PointerButton::Primary,
        pressed: down,
        modifiers: Modifiers::default(),
    }
}
pub(super) fn frame(d: &mut Driver, events: Vec<Event>, size: [u32; 2]) -> FullOutput {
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
pub(super) fn texts(d: &mut Driver, size: [u32; 2]) -> Vec<(String, Rect)> {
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
/// Draws the panels over plain ground.
pub(super) struct Easel {
    gpu: Gpu,
    target: wgpu::Texture,
    display: Display,
}
impl Easel {
    pub fn new(d: &mut Driver) -> Self {
        let gpu = Gpu::new(&wgpu::Instance::default(), None)
            .expect("a graphics driver, which may be Mesa's lavapipe");
        let target = offscreen(&gpu.device, SIZE);
        let display = Display::new(&gpu, target.format());
        d.ctx = display.ctx.clone();
        Self {
            gpu,
            target,
            display,
        }
    }
    pub fn draw(&mut self, d: &mut Driver) -> Vec<u8> {
        d.ctx = self.display.ctx.clone();
        let out = frame(d, vec![], SIZE);
        let view = self.target.create_view(&Default::default());
        let mut encoder = self.gpu.device.create_command_encoder(&Default::default());
        // Land in the sun, so that the edges of the panels show.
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
        self.display.paint(&self.gpu, encoder, &view, SIZE, out);
        self.gpu.read_pixels(&self.target).unwrap()
    }
}
/// Leaves a picture in the folder of `OXEL_PICTURES`, if that is set.
pub(super) fn keep(name: &str, pixels: Vec<u8>) {
    if let Some(dir) = std::env::var_os("OXEL_PICTURES") {
        let picture = image::RgbaImage::from_raw(SIZE[0], SIZE[1], pixels).unwrap();
        let file = PathBuf::from(dir).join(format!("{name}.png"));
        picture.save(file).unwrap();
    }
}
impl Driver {
    fn new() -> Self {
        Self::on("divide")
    }
    pub fn on(map: &str) -> Self {
        Self::with(&["--map", map])
    }
    pub fn with(said: &[&str]) -> Self {
        let ctx = Context::default();
        let hud = Hud::new(&ctx);
        let opts = Options::parse_from(["test"].iter().chain(said));
        let site = opts.site().unwrap();
        let mut field = Field::new(opts.map, site, opts.seed, opts.craft);
        let game = Game::new(&opts, site, &mut field);
        let mut test = Self {
            ctx,
            hud,
            game,
            field,
            time: 0.,
        };
        test.input(vec![Event::PointerMoved(pos2(1080., 550.))]);
        test
    }
    pub fn input(&mut self, events: Vec<Event>) {
        self.at(events, SIZE);
    }
    fn at(&mut self, events: Vec<Event>, size: [u32; 2]) {
        let raw = RawInput {
            screen_rect: Some(bounds(0., 0., size[0] as f32, size[1] as f32)),
            events,
            focused: true,
            ..Default::default()
        };
        self.ctx
            .run_ui(raw, |ui| self.hud.draw(ui, &mut self.game, Some(1. / 120.)))
            .drop_without_applying_deltas();
        let asked = self
            .game
            .commands(size, |p| self.field.world.sample(p).height);
        self.field.command(asked);
    }
    /// The texts that one can read now in a window of this size.
    fn reads(&mut self, events: Vec<Event>, size: [u32; 2]) -> Vec<String> {
        let screen = bounds(0., 0., size[0] as f32, size[1] as f32);
        self.time += 1. / 60.;
        let raw = RawInput {
            screen_rect: Some(screen),
            time: Some(self.time),
            events,
            focused: true,
            ..Default::default()
        };
        let out = self
            .ctx
            .run_ui(raw, |ui| self.hud.draw(ui, &mut self.game, Some(1. / 60.)));
        let mut all = vec![];
        for s in &out.shapes {
            if let egui::Shape::Text(line) = &s.shape
                && s.clip_rect
                    .intersect(screen)
                    .expand(0.5)
                    .contains_rect(line.visual_bounding_rect())
            {
                all.push(line.galley.text().to_owned());
            }
        }
        out.drop_without_applying_deltas();
        all
    }
    /// One tick, with the driving input it saw.
    pub fn advance(&mut self) -> Option<Controls> {
        self.field.step(STEP);
        self.field.report.applied.map(|h| h.controls)
    }
    /// Let the panels see the last tick.
    pub fn show(&mut self) {
        self.game.watch(&mut self.field, STEP);
    }
    fn volume(&self) -> f64 {
        self.field.world.inventory().minerals_m3.iter().sum::<f64>()
    }
}
#[test]
fn throttle_tap_between_ticks_matches_exactly_one_pressed_step() {
    let mut tapped = Driver::new();
    let mut held = Driver::new();
    let mut idle = Driver::new();
    let press = key(Key::W, Key::W, true, Modifiers::NONE);
    let release = key(Key::W, Key::W, false, Modifiers::NONE);
    tapped.input(vec![press.clone()]);
    tapped.input(vec![release.clone()]);
    tapped.input(vec![]);
    held.input(vec![press]);
    for i in 0..3 {
        for driver in [&mut tapped, &mut held, &mut idle] {
            driver.advance();
        }
        assert_ne!(
            tapped.field.world.pose().velocity,
            idle.field.world.pose().velocity,
            "tap lost at tick {i}"
        );
        assert_eq!(
            tapped.field.world.pose().velocity,
            held.field.world.pose().velocity,
            "tap repeated at tick {i}"
        );
        if i == 0 {
            held.input(vec![release.clone()]);
        }
    }
}

#[test]
fn steering_brake_and_reverse_taps_survive_only_until_the_next_tick() {
    let mut d = Driver::new();
    d.input(
        [Key::ArrowRight, Key::S, Key::Space]
            .into_iter()
            .flat_map(tap)
            .collect(),
    );
    let first = d.advance().unwrap();
    assert_eq!((first.steer, first.throttle, first.brake), (-1., -1., true));
    let second = d.advance().unwrap();
    assert_eq!(
        (second.steer, second.throttle, second.brake),
        (0., 0., false)
    );
    d.input(
        [Key::W, Key::ArrowDown, Key::A, Key::D]
            .into_iter()
            .flat_map(tap)
            .collect(),
    );
    let counter = d.advance().unwrap();
    // Gas against the rear brake. Left and right cancel.
    assert_eq!((counter.steer, counter.throttle), (0., 1.));
    assert!(counter.handbrake && !counter.brake);
}
#[test]
fn reset_focus_loss_and_pause_drop_pending_taps() {
    let mut d = Driver::new();
    let epoch = d.field.report.epoch;
    d.input(tap(Key::W));
    d.input(
        [true, false]
            .map(|pressed| key(Key::R, Key::R, pressed, Modifiers::SHIFT))
            .to_vec(),
    );
    assert_ne!(
        d.field.report.epoch, epoch,
        "Shift+R did not reset the site"
    );
    assert_eq!(d.advance().unwrap().throttle, 0.);
    for stop in [Key::R, Key::P, Key::Escape] {
        d.input(tap(Key::W));
        match stop {
            Key::P => {
                d.input(tap(Key::P));
                assert!(d.advance().is_none());
                d.input(tap(Key::W));
                d.input(tap(Key::P));
            }
            Key::R => d.input(tap(Key::R)),
            _ => d.input(vec![
                Event::WindowFocused(false),
                Event::WindowFocused(true),
            ]),
        }
        let first = d.advance().unwrap();
        assert_eq!(first.throttle, 0., "{stop:?}");
    }
}
#[test]
fn small_window_can_drive_toggle_and_paint_beside_the_truck() {
    let mut d = Driver::new();
    let size = [640, 360];
    let click = |d: &mut Driver, pos: egui::Pos2| {
        d.at(vec![Event::PointerMoved(pos)], size);
        for pressed in [true, false] {
            d.at(
                vec![Event::PointerButton {
                    pos,
                    button: PointerButton::Primary,
                    pressed,
                    modifiers: Modifiers::NONE,
                }],
                size,
            );
        }
    };
    d.at(vec![], size);
    let before = d.game.desk.control.low_gear;
    let low = texts(&mut d, size).into_iter().find(|t| t.0 == "LOW");
    click(&mut d, low.expect("the switch").1.center());
    assert_ne!(d.game.desk.control.low_gear, before);
    d.at(tap(Key::Num3), size);
    click(&mut d, pos2(480., 220.));
    d.advance();
    assert!(d.volume() > 0., "brush panel covered the terrain");
}
#[test]
fn steering_and_braking_never_focus_the_instruments() {
    let mut d = Driver::new();
    for k in [Key::Tab, Key::ArrowRight, Key::ArrowDown, Key::Space] {
        d.input(tap(k));
        assert!(
            d.ctx.memory(|m| m.focused()).is_none(),
            "keyboard focus after {k:?}"
        );
        assert!(d.hud.panel == Some(Panel::Telemetry));
    }
}
#[test]
fn physical_steering_and_shifted_camera_release() {
    let mut d = Driver::new();
    d.input(vec![key(
        Key::Semicolon,
        Key::Semicolon,
        true,
        Modifiers::NONE,
    )]);
    d.input(vec![key(
        Key::Colon,
        Key::Semicolon,
        false,
        Modifiers::SHIFT,
    )]);
    let p = d.game.desk.camera.target;
    d.input(vec![]);
    assert_eq!(p, d.game.desk.camera.target);
    d.input(vec![key(
        Key::Semicolon,
        Key::Semicolon,
        true,
        Modifiers::NONE,
    )]);
    assert_ne!(
        p, d.game.desk.camera.target,
        "fresh press after a shifted release"
    );
    d.input(vec![key(Key::Z, Key::W, true, Modifiers::NONE)]);
    assert_eq!(d.game.desk.control.throttle, 1.);
}
#[test]
fn changing_shift_during_a_hold_does_not_repeat_a_tool_shortcut() {
    let mut d = Driver::new();
    d.input(vec![key(
        Key::CloseBracket,
        Key::CloseBracket,
        true,
        Modifiers::NONE,
    )]);
    let radius = d.game.desk.brush.radius;
    d.input(vec![key(
        Key::CloseCurlyBracket,
        Key::CloseBracket,
        true,
        Modifiers::SHIFT,
    )]);
    assert_eq!(radius, d.game.desk.brush.radius);
}
#[test]
fn rescue_disarms_the_held_throttle_until_key_up() {
    let mut d = Driver::new();
    d.input(vec![key(Key::W, Key::W, true, Modifiers::NONE)]);
    d.input(tap(Key::R));
    d.input(vec![key(Key::W, Key::W, true, Modifiers::NONE)]);
    assert_eq!(d.game.desk.control.throttle, 0.);
    d.input(vec![key(Key::W, Key::W, false, Modifiers::NONE)]);
    d.input(vec![key(Key::W, Key::W, true, Modifiers::NONE)]);
    assert_eq!(d.game.desk.control.throttle, 1.);
}
#[test]
fn losing_and_regaining_focus_between_frames_disarms_earlier_keys() {
    let mut d = Driver::new();
    d.input(vec![
        key(Key::W, Key::W, true, Modifiers::NONE),
        Event::WindowFocused(false),
        Event::WindowFocused(true),
        key(Key::Space, Key::Space, true, Modifiers::NONE),
    ]);
    assert_eq!(d.game.desk.control.throttle, 0.);
    assert!(d.game.desk.control.brake);
}
#[test]
fn modified_tab_does_not_activate_the_overlay() {
    let mut d = Driver::new();
    d.input(vec![key(Key::Tab, Key::Tab, true, Modifiers::SHIFT)]);
    assert!(d.hud.panel.is_none());
}
#[test]
fn dismissing_help_never_pours_soil() {
    let mut d = Driver::new();
    d.input(tap(Key::Num3));
    d.input(tap(Key::F1));
    d.input(vec![mouse(true)]);
    assert!(!d.game.desk.pressing);
    d.advance();
    d.input(vec![]);
    d.advance();
    d.input(vec![mouse(false)]);
    d.advance();
    assert!(d.hud.panel.is_none());
    assert!(d.volume().abs() < 1e-8);
}
#[test]
fn a_tap_between_steps_is_retained_exactly_once() {
    let click = || {
        let mut d = Driver::new();
        d.input(tap(Key::Num3));
        d.input(vec![mouse(true), mouse(false)]);
        assert!(d.game.cursor.is_some());
        d
    };
    let mut slow = click();
    slow.advance();
    let one = slow.volume();
    assert!(one > 0.);
    slow.advance();
    slow.advance();
    let mut fast = click();
    fast.input(vec![Event::PointerMoved(pos2(1090., 540.))]);
    fast.advance();
    assert!((fast.volume() - one).abs() < 1e-8, "fast screen lost click");
    assert!(
        (slow.volume() - one).abs() < 1e-8,
        "slow screen duplicated click"
    );
}
#[test]
fn slow_motion_is_announced_only_while_it_lasts() {
    let mut d = Driver::new();
    let mut after = |seconds: f64, rate: f32, paused: bool| {
        (d.game.desk.rate, d.game.desk.paused) = (rate, paused);
        let raw = RawInput {
            screen_rect: Some(bounds(0., 0., 1440., 900.)),
            focused: true,
            ..Default::default()
        };
        let out = d
            .ctx
            .run_ui(raw, |ui| d.hud.draw(ui, &mut d.game, Some(seconds)));
        let found = out.shapes.iter().any(|s| match &s.shape {
            egui::Shape::Text(text) => text.galley.text().contains("Runs at 70 %"),
            _ => false,
        });
        out.drop_without_applying_deltas();
        found
    };
    assert!(!after(2., 1., false));
    // A craft that comes into the world takes a tenth of a second.
    assert!(!after(0.1, 0.7, false));
    assert!(!after(0.1, 1., false));
    assert!(after(1., 0.7, false));
    assert!(!after(1., 0.7, true));
    assert!(!after(1., 0.99, false));
}
#[test]
fn the_wind_slider_reaches_the_world() {
    let mut test = Driver::new();
    test.advance();
    assert_eq!(test.field.world.wind(), test.game.desk.map.wind);
    test.hud.toggle(Panel::Setup);
    test.input(vec![]);
    // The fourth row of the panel, near the right end of its slider.
    let at = pos2(SIZE[0] as f32 - 140., 222.);
    let press = |down: bool| Event::PointerButton {
        pos: at,
        button: PointerButton::Primary,
        pressed: down,
        modifiers: Modifiers::default(),
    };
    test.input(vec![Event::PointerMoved(at)]);
    test.input(vec![press(true)]);
    test.input(vec![press(false)]);
    test.advance();
    let speed = test.field.world.wind().speed;
    assert!((25. ..=40.).contains(&speed), "{speed} m/s");
}
/// The player asks for weather that passes, and for another hour, and has it by
/// hand again afterwards.
#[test]
fn weather_passes_when_the_player_asks_for_it() {
    let mut test = Driver::on("divide");
    test.hud.toggle(Panel::Setup);
    let click = |test: &mut Driver, x: f32, y: f32| {
        let at = pos2(SIZE[0] as f32 - x, y);
        let button = |pressed| Event::PointerButton {
            pos: at,
            button: PointerButton::Primary,
            pressed,
            modifiers: Modifiers::default(),
        };
        test.input(vec![Event::PointerMoved(at)]);
        test.input(vec![button(true)]);
        test.input(vec![button(false)]);
        test.advance();
        test.show();
        test.input(vec![]);
    };
    test.input(vec![]);
    // The second chip of the first row.
    click(&mut test, 80., 126.);
    let noon = test.game.desk.outside.expect("weather over Divide");
    assert!(
        (noon.hour - 12.).abs() < 0.1 && noon.day == test.game.desk.map.climate.day,
        "{noon:?}"
    );
    assert!(test.field.world.sky().is_some() && test.game.light().day.unwrap().sun[1] > 0.3);
    // At the ford the last spring snow thaws during the day.
    assert!(noon.celsius > 0. && noon.snow == 0., "{noon:?}");
    // Near the left end of the third row: after midnight.
    click(&mut test, 254., 190.);
    assert!(
        test.game.desk.outside.unwrap().hour < 3.,
        "{:?}",
        test.game.desk.outside
    );
    assert!(test.game.light().day.unwrap().sun[1] < -0.3);
    click(&mut test, 220., 126.);
    assert!(test.game.light().day.is_none() && test.field.world.sky().is_none());
    assert_eq!(test.field.world.wind(), test.game.desk.map.wind);
}
#[test]
fn board_the_skiff_from_the_jetty_and_fill_the_spare_seats() {
    let mut d = Driver::with(&["--map", "lake", "--site", "slip", "--craft", "skiff"]);
    let step = |d: &mut Driver, events| {
        d.input(events);
        d.advance();
        d.show();
    };
    step(&mut d, vec![]);
    assert_eq!(d.game.here().seated.len(), 1);
    step(&mut d, tap(Key::E));
    assert!(d.game.here().card.is_person());
    let at = d.game.here().at;
    let bed = d.field.world.sample(at);
    let [x, y, _] = at.relative_to(oxel_ground::Location::ZERO);
    assert!(
        bed.water > 0.7 && y > bed.height + bed.water && (x - 31.).abs() < 0.8,
        "off the jetty at {at:?} in {} m of water",
        bed.water
    );
    assert_eq!(d.game.desk.near.unwrap().key, "skiff");
    assert!(
        d.game
            .crafts
            .iter()
            .find(|s| s.card.key == "skiff")
            .unwrap()
            .seated
            .is_empty()
    );
    for (n, key) in [Key::E, Key::N, Key::Y].into_iter().enumerate() {
        step(&mut d, tap(key));
        assert_eq!(d.game.here().card.key, "skiff");
        assert_eq!(d.game.here().seated.len(), n + 1);
    }
}

#[test]
fn a_key_gets_out_and_into_what_is_near_and_the_pickup_stays_behind_braked() {
    let mut d = Driver::new();
    let step = |d: &mut Driver, event: Vec<Event>| {
        d.input(event);
        let applied = d.advance();
        d.show();
        applied
    };
    step(&mut d, tap(Key::E));
    assert!(d.game.here().card.is_person() && d.game.desk.near.is_some_and(|c| c.is_pickup()));
    step(&mut d, tap(Key::E));
    assert!(d.game.desk.craft.is_pickup() && d.game.crafts.iter().all(|c| !c.card.is_person()));
    // From the menu the crate comes to the player.
    d.game.desk.enter = crate::craft::Card::find("crate");
    step(&mut d, vec![]);
    assert_eq!(d.game.here().card.key, "crate");
    step(&mut d, vec![key(Key::W, Key::W, true, Modifiers::NONE)]);
    let parked = d.field.world.pose().position;
    for _ in 0..90 {
        step(&mut d, vec![]);
    }
    let moved = d.field.world.pose().position.relative_to(parked);
    assert!(
        moved[0].hypot(moved[2]) < 0.1,
        "the pickup drove off by {moved:?}"
    );
    assert!(d.game.here().speed() > 0.1, "the crate got no push");
    // Out of it on foot, and the key that is still down does not make them walk.
    step(&mut d, tap(Key::E));
    let first = step(&mut d, vec![]).unwrap();
    assert!(d.game.here().card.is_person() && first.throttle == 0.);
    assert_eq!(d.game.desk.near.map(|c| c.key), Some("crate"));
}
/// A frame with this input, a tick and what the panel of the camera says then.
fn viewed(d: &mut Driver, events: Vec<Event>) -> String {
    d.input(events);
    d.advance();
    d.show();
    let names = [
        "Free camera",
        "Chase camera",
        "Orbit camera",
        "First person",
        "Bonnet",
        "Cab",
        "Helm",
    ];
    let read = d.reads(vec![], SIZE);
    let mut shown = read.iter().filter(|t| names.contains(&t.as_str()));
    let name = shown.next().expect("the panel names the view").clone();
    assert!(shown.next().is_none());
    name
}
#[test]
fn one_key_goes_through_all_views_and_each_has_its_name() {
    let mut d = Driver::new();
    assert_eq!(viewed(&mut d, vec![]), "Chase camera");
    let range = d.game.desk.camera.range;
    for name in ["Bonnet", "Cab", "Orbit camera", "Chase camera"] {
        assert_eq!(viewed(&mut d, tap(Key::C)), name);
    }
    assert_eq!(d.game.desk.camera.range, range);
    assert_eq!(d.game.desk.camera.roll, 0.);
    // Out of the free camera back to where it was, and there through a rescue.
    viewed(&mut d, tap(Key::C));
    assert_eq!(viewed(&mut d, tap(Key::C)), "Cab");
    d.game.desk.camera.fly(1., 0., 0.);
    assert_eq!(viewed(&mut d, vec![]), "Free camera");
    assert_eq!(viewed(&mut d, tap(Key::C)), "Cab");
    assert_eq!(viewed(&mut d, tap(Key::R)), "Cab");
}
#[test]
fn the_eye_rides_on_the_truck_that_is_drawn_and_no_wall_lifts_it_out() {
    let mut d = Driver::new();
    let wall = |d: &Driver| d.game.floor(&d.game.view(), |_| 1000.);
    assert!(wall(&d) > 900.);
    viewed(&mut d, tap(Key::C));
    viewed(&mut d, tap(Key::C));
    d.input(vec![key(Key::W, Key::W, true, Modifiers::NONE)]);
    for tick in 0..120 {
        viewed(&mut d, vec![]);
        let pose = d.game.pose;
        let eye = glam::DVec3::from_array(d.game.view().eye().relative_to(pose.position));
        let eye = glam::DQuat::from_array(pose.orientation).inverse() * eye;
        let place = glam::DVec3::from_array(d.game.desk.eye.unwrap().at);
        assert!((eye - place).length() < 1e-6, "{eye} in tick {tick}");
    }
    assert!(d.game.here().speed() > 1.);
    assert_eq!(wall(&d), f64::MIN);
}
#[test]
fn whoever_looks_out_of_a_head_goes_on_doing_so_in_the_next_craft() {
    let mut d = Driver::new();
    // From the bonnet they are seen from outside, as ever.
    viewed(&mut d, tap(Key::C));
    assert_eq!(viewed(&mut d, tap(Key::E)), "Orbit camera");
    assert_eq!(viewed(&mut d, tap(Key::E)), "Chase camera");
    viewed(&mut d, tap(Key::C));
    viewed(&mut d, tap(Key::C));
    assert_eq!(viewed(&mut d, tap(Key::E)), "First person");
    assert_eq!(viewed(&mut d, tap(Key::E)), "Cab");
    // And from there outside again, as far away as ever.
    viewed(&mut d, tap(Key::C));
    assert_eq!(viewed(&mut d, tap(Key::C)), "Chase camera");
    assert_eq!(d.game.desk.camera.range, 8.4);
}
#[test]
fn the_wheel_zooms_both_ways_while_running() {
    let wheel = |delta, modifiers| Event::MouseWheel {
        unit: egui::MouseWheelUnit::Line,
        delta,
        phase: egui::TouchPhase::Move,
        source: egui::MouseWheelSource::Unknown,
        modifiers,
    };
    for (shift, amount) in [(Key::ShiftLeft, 1.), (Key::ShiftRight, -1.)] {
        let mut d = Driver::with(&["--map", "grounds", "--craft", "person"]);
        let range = d.game.desk.camera.range;
        // A sideways swipe is still being smoothed when the wheel turns.
        d.input(vec![wheel(vec2(-2. * amount, 0.), Modifiers::NONE)]);
        assert_eq!(range, d.game.desk.camera.range);
        let delta = match shift {
            Key::ShiftLeft => vec2(0., amount),
            _ => vec2(amount, 0.),
        };
        d.input(vec![
            Event::ModifiersChanged(Modifiers::SHIFT),
            key(shift, shift, true, Modifiers::SHIFT),
            key(Key::W, Key::W, true, Modifiers::SHIFT),
            wheel(delta, Modifiers::SHIFT),
        ]);
        assert_eq!(d.advance().unwrap().throttle, 1.);
        assert!(d.field.report.applied.unwrap().held.has(Key::ShiftLeft));
        let now = d.game.desk.camera.range;
        assert!((range - now) * f64::from(amount) > 0., "{range} to {now} m");
        // Releasing the key must not swallow the rest of a smoothed notch.
        d.input(vec![
            key(shift, shift, false, Modifiers::NONE),
            Event::ModifiersChanged(Modifiers::NONE),
        ]);
        assert!((now - d.game.desk.camera.range) * f64::from(amount) > 0.);
    }
}
#[test]
fn the_wheel_zooms_out_of_a_craft_and_back() {
    let mut d = Driver::new();
    let usual = d.game.desk.camera.fov;
    assert_eq!(usual, oxel_ground_render::camera::FOV);
    viewed(&mut d, tap(Key::C));
    let own = d.game.desk.camera.fov;
    assert_eq!(own, d.game.desk.comfort.camera.own_wide);
    d.game.desk.zoom(5.);
    assert_eq!(viewed(&mut d, vec![]), "Bonnet");
    assert!(d.game.desk.camera.fov < 0.7 * own);
    d.game.desk.zoom(-50.);
    viewed(&mut d, vec![]);
    assert!((d.game.desk.camera.fov - own).abs() < 1e-9);
    // One step more leaves the craft, and enough of them the other way lead to its seat.
    d.game.desk.zoom(-1.);
    assert_eq!(viewed(&mut d, vec![]), "Chase camera");
    let outside = d.game.desk.camera.range;
    assert!(outside > 4., "{outside} m");
    d.game.desk.zoom(-1.);
    assert_eq!(viewed(&mut d, vec![]), "Chase camera");
    for _ in 0..40 {
        d.game.desk.zoom(1.);
        if viewed(&mut d, vec![]) == "Cab" {
            break;
        }
    }
    assert_eq!(viewed(&mut d, vec![]), "Cab");
    d.game.desk.zoom(-60.);
    d.game.desk.zoom(-1.);
    assert_eq!(viewed(&mut d, vec![]), "Chase camera");
    assert_eq!(d.game.desk.camera.fov, usual);
}
#[test]
fn a_zoom_out_of_one_craft_is_none_out_of_the_next() {
    let mut d = Driver::new();
    viewed(&mut d, tap(Key::C));
    assert_eq!(viewed(&mut d, tap(Key::C)), "Cab");
    let own = d.game.desk.camera.fov;
    d.game.desk.zoom(9.);
    viewed(&mut d, vec![]);
    assert!(d.game.desk.camera.fov < 0.5 * own);
    assert_eq!(viewed(&mut d, tap(Key::E)), "First person");
    assert_eq!(viewed(&mut d, tap(Key::E)), "Cab");
    assert_eq!(d.game.desk.camera.fov, own);
}
#[test]
fn a_bystander_stands_outside_and_leaves_no_trace() {
    let mut d = Driver::new();
    let usual = (d.game.desk.camera.range, d.game.desk.camera.fov);
    let event = |d: &mut Driver, line: &str| {
        let e = serde_json::from_str(line).unwrap();
        d.game.event(&mut d.field, &e).unwrap();
    };
    event(&mut d, r#"{"tick":0,"watch":{"beside":[30,3,0]}}"#);
    for _ in 0..2 {
        viewed(&mut d, tap(Key::C));
        d.game.bystand(&d.field.world);
        let camera = &d.game.desk.camera;
        assert_eq!((camera.fov, camera.roll), (usual.1, 0.));
        assert!(camera.range > 20., "{}", camera.range);
    }
    event(&mut d, r#"{"tick":1,"camera":"cab"}"#);
    assert_eq!(viewed(&mut d, vec![]), "Cab");
    event(&mut d, r#"{"tick":2,"camera":"behind"}"#);
    viewed(&mut d, vec![]);
    assert_eq!(d.game.desk.camera.range, usual.0);
}
#[test]
fn nobody_looks_out_of_a_craft_that_they_are_not_in() {
    let mut d = Driver::on("hall");
    let e = serde_json::from_str(r#"{"tick":0,"craft":"boat","camera":"helm"}"#).unwrap();
    d.game.event(&mut d.field, &e).unwrap();
    d.advance();
    d.show();
    assert!(d.game.here().exhibit.is_some() && d.game.desk.looks_out().is_none());
}
#[test]
fn from_the_seat_the_hands_are_in_the_picture_and_no_tool_before_them() {
    use oxel_walker::skeleton::Joint;
    let mut d = Driver::new();
    let tools = |d: &mut Driver| d.reads(vec![], SIZE).contains(&"Grade".to_owned());
    assert!(tools(&mut d));
    viewed(&mut d, tap(Key::C));
    assert_eq!(viewed(&mut d, tap(Key::C)), "Cab");
    let view = d.game.view();
    let driver = d.game.here().seated[0];
    for size in [[1920, 1080], [5120, 1440]] {
        let lens = view.lens(view.target, size, f64::MIN);
        for joint in [Joint::HandL, Joint::HandR] {
            let at = driver.place.translated(driver.joints[joint as usize].at);
            let at = glam::DVec3::from_array(at.relative_to(lens.anchor));
            let seen = lens.view_proj_f64.project_point3(at);
            assert!(
                seen.x.abs() < 0.9 && (-1.0..-0.3).contains(&seen.y),
                "{seen}"
            );
        }
    }
    // One takes a tool by its key, and with it come the others.
    assert!(!tools(&mut d));
    viewed(&mut d, tap(Key::Num2));
    assert!(tools(&mut d));
    viewed(&mut d, tap(Key::Num1));
    assert!(!tools(&mut d));
}
#[test]
fn a_script_chooses_the_view() {
    let mut d = Driver::with(&["--map", "lake"]);
    let event = |d: &mut Driver, line: &str| {
        let e = serde_json::from_str(line).unwrap();
        d.game.event(&mut d.field, &e)
    };
    event(&mut d, r#"{"tick":0,"camera":"cab","yaw":0.5}"#).unwrap();
    assert_eq!(viewed(&mut d, vec![]), "Cab");
    let aside = d.game.desk.camera.yaw - d.game.here().heading();
    assert!((aside - 0.5).abs() < 0.02, "{aside}");
    // In one line with the craft that has it.
    event(
        &mut d,
        r#"{"tick":1,"craft":"boat","camera":"helm","yaw":-0.3}"#,
    )
    .unwrap();
    assert_eq!(viewed(&mut d, vec![]), "Helm");
    let aside = d.game.desk.camera.yaw - d.game.here().heading();
    assert!((aside.sin() + 0.3_f64.sin()).abs() < 0.03, "{aside}");
    event(&mut d, r#"{"tick":2,"camera":"behind"}"#).unwrap();
    assert_eq!(viewed(&mut d, vec![]), "Chase camera");
    let wrong = event(&mut d, r#"{"tick":3,"camera":"attic"}"#).unwrap_err();
    assert!(
        wrong.to_string().contains("behind, bow, helm, orbit"),
        "{wrong}"
    );
}
#[test]
fn a_craft_gets_its_own_keys_and_the_lab_keeps_the_rest() {
    let mut d = Driver::new();
    d.game.desk.enter = crate::craft::Card::find("crate");
    d.input(vec![]);
    d.advance();
    d.show();
    d.input([key(Key::ShiftLeft, Key::ShiftLeft, true, Modifiers::SHIFT)].into());
    d.input(tap(Key::B));
    let drive = d.game.desk.control.four_wheel_drive;
    d.input(tap(Key::F));
    assert_eq!(
        d.game.desk.control.four_wheel_drive, drive,
        "F switched the pickup from afar"
    );
    // Each frame with a new key gets a tick of its own.
    d.field.step(STEP);
    assert!(d.field.report.applied.unwrap().tapped.has(Key::ShiftLeft));
    d.field.step(STEP);
    let helm = d.field.report.applied.unwrap();
    assert!(helm.held.has(Key::ShiftLeft) && helm.tapped.has(Key::B) && !helm.held.has(Key::B));
    d.input(vec![]);
    d.field.step(STEP);
    assert_eq!(
        d.field.report.applied.unwrap().tapped,
        Default::default(),
        "a tap lasted two ticks"
    );
}
#[test]
fn the_hall_runs_again_goes_on_and_slows_down_by_key() {
    let mut d = Driver::on("hall");
    let step = |d: &mut Driver, event: Vec<Event>| {
        d.input(event);
        d.advance();
        d.show();
        d.game.here().exhibit.as_ref().expect("an experiment").time
    };
    let first = d.game.desk.site.key;
    step(&mut d, tap(Key::M));
    assert_eq!(d.game.desk.speed(), 0.25);
    let ran = (0..30).fold(0., |_, _| step(&mut d, vec![]));
    let again = step(&mut d, tap(Key::Space));
    assert!(
        ran > 20. * STEP && again < 5. * STEP,
        "from {ran} s to {again} s"
    );
    // To the next one and back, by either pair of keys.
    for (on, back) in [(Key::D, Key::A), (Key::ArrowRight, Key::ArrowLeft)] {
        step(&mut d, tap(on));
        assert_ne!(d.game.desk.site.key, first);
        step(&mut d, tap(back));
        assert_eq!(d.game.desk.site.key, first);
    }
}

#[test]
fn a_short_experiment_begins_slowed_unless_the_player_chose_a_speed() {
    let mut d = Driver::on("hall");
    let key = |d: &mut Driver, key: Key| {
        d.input(tap(key));
        d.advance();
        d.show();
        let desk = &d.game.desk;
        (desk.site.show.expect("an experiment").pace, desk.speed())
    };
    let shows = d.game.desk.map.sites.iter().filter_map(|s| s.show);
    let slowed = shows.clone().position(|s| s.pace < 1.);
    let slowed = slowed.expect("one that begins slowed");
    assert!(slowed > 0 && shows.clone().all(|s| (0.0625..=1.).contains(&s.pace)));
    for _ in 1..slowed {
        assert_eq!(key(&mut d, Key::D), (1., 1.));
    }
    assert_eq!(key(&mut d, Key::D), (0.25, 0.25));
    // It is no choice of the player, so it neither goes along nor into a configuration.
    assert_eq!(Configuration::of("", &mut d.game.desk.time).values.len(), 0);
    assert_eq!(key(&mut d, Key::A), (1., 1.));
    // In real time after all, and it stays so when it runs again.
    key(&mut d, Key::D);
    key(&mut d, Key::M);
    assert_eq!(key(&mut d, Key::M), (0.25, 1.));
    assert_eq!(key(&mut d, Key::Space), (0.25, 1.));
    // Slower by choice goes along.
    key(&mut d, Key::A);
    key(&mut d, Key::M);
    assert_eq!(key(&mut d, Key::M), (1., 0.0625));
    assert_eq!(key(&mut d, Key::D), (0.25, 0.0625));
}

#[test]
fn every_place_and_craft_can_be_reached_in_a_window_of_any_height() {
    for height in [360, 720, 900, 1440] {
        for map in MAPS.iter() {
            let mut d = Driver::on("divide");
            // The panel needs no more of a map than its table.
            (d.game.desk.map, d.game.desk.site) = (map, &map.sites[0]);
            d.hud.panel = Some(Panel::Sites);
            let size = [1280, height];
            let places: Vec<_> = map.sites.iter().map(|s| s.label).collect();
            let crafts = FLEET
                .iter()
                .filter(|c| map.sites[0].show.is_none() && map.takes(c))
                .map(|c| c.label);
            let wanted: Vec<_> = MAPS
                .iter()
                .map(|m| m.label)
                .chain(places)
                .chain(crafts)
                .collect();
            // A low window is a wide one, where the panels stand further in.
            let spread = d.game.desk.comfort.interface.spread as f32 * height as f32;
            let over = pos2(
                180. + 0.5 * (size[0] as f32 - spread).max(0.),
                0.6 * height as f32,
            );
            let mut seen = d.reads(vec![Event::PointerMoved(over)], size);
            let missing = |seen: &[String]| {
                wanted
                    .iter()
                    .filter(|w| !seen.iter().any(|s| s == *w))
                    .copied()
                    .collect::<Vec<_>>()
            };
            if height >= 720 && map.key != "hall" {
                assert_eq!(
                    missing(&seen),
                    [""; 0],
                    "{} needs scrolling at {height}",
                    map.key
                );
            }
            for _ in 0..60 {
                let wheel = Event::MouseWheel {
                    unit: egui::MouseWheelUnit::Point,
                    delta: vec2(0., -30.),
                    phase: egui::TouchPhase::Move,
                    source: egui::MouseWheelSource::Unknown,
                    modifiers: Modifiers::NONE,
                };
                seen.extend(d.reads(vec![wheel], size));
            }
            assert_eq!(missing(&seen), [""; 0], "{} at {height}", map.key);
        }
    }
}
fn click(d: &mut Driver, label: &str) {
    let pos = texts(d, SIZE)
        .into_iter()
        .find(|(s, _)| s == label)
        .unwrap()
        .1
        .center();
    for pressed in [true, false] {
        d.input(vec![
            Event::PointerMoved(pos),
            Event::PointerButton {
                pos,
                pressed,
                button: PointerButton::Primary,
                modifiers: Modifiers::NONE,
            },
        ]);
    }
}

#[test]
fn ray_reconstruction_only_appears_for_supported_rays_and_remembers_off() {
    use oxel_ground::systems::params::Value;
    use oxel_ground_render::Upscale;
    let mut d = Driver::on("grounds");
    d.game.desk.traces = true;
    d.hud.panel = Some(Panel::Setup);
    let shows = |d: &mut Driver| texts(d, SIZE).iter().any(|(s, _)| s == "DLSS RR");
    d.game
        .desk
        .set("drawing/ray traced light", Value::Switch(true));
    assert!(!shows(&mut d));
    d.game.desk.offer_dlss();
    assert!(shows(&mut d));
    assert_eq!(d.game.desk.picture.upscale, Upscale::DlssBalanced);
    let indicator = |d: &mut Driver| {
        texts(d, SIZE)
            .into_iter()
            .find(|(s, _)| s.starts_with("DLSS RR  /"))
    };
    assert!(indicator(&mut d).is_none());
    d.game.desk.dlss = Some(true);
    assert!(indicator(&mut d).unwrap().1.width() < super::CAMERA_WIDTH - 54.);
    d.game.desk.dlss = Some(false);
    for (caption, choice) in [
        ("Performance", Upscale::DlssPerformance),
        ("Quality", Upscale::DlssQuality),
        ("Balanced", Upscale::DlssBalanced),
        ("Off", Upscale::Off),
    ] {
        click(&mut d, caption);
        assert_eq!(d.game.desk.picture.upscale, choice);
    }
    click(&mut d, "Ray traced light");
    assert!(!shows(&mut d));
    let relaunch = |old: &mut Driver, card: bool| {
        let habits = crate::tuning::Habits::of(&mut old.game.desk);
        let mut next = Driver::on("grounds");
        habits.take_up(&mut next.game.desk, &Options::parse_from(["lab"]));
        if card {
            next.game.desk.offer_dlss();
        }
        next
    };
    // Off is the usual choice of a build without DLSS, which must hand it on all the same.
    let mut without = relaunch(&mut d, false);
    let mut next = relaunch(&mut without, true);
    assert_eq!(next.game.desk.picture.upscale, Upscale::Off);
    let explicit = Value::Choice("DLSS RR balanced".into());
    next.game.desk.set("picture/upscale", explicit);
    let mut without = relaunch(&mut next, false);
    assert_eq!(without.game.desk.picture.upscale, Upscale::DlssBalanced);
    let again = relaunch(&mut without, true);
    assert_eq!(again.game.desk.picture.upscale, Upscale::DlssBalanced);
}

#[test]
fn starting_fresh_requires_one_confirmation_for_this_place() {
    let mut d = Driver::on("grounds");
    d.hud.panel = Some(Panel::Sites);
    let epoch = d.field.report.epoch;
    click(&mut d, "Start this place fresh");
    assert_eq!(d.field.report.epoch, epoch);
    click(&mut d, "Cancel");
    assert_eq!(d.field.report.epoch, epoch);
    click(&mut d, "Start this place fresh");
    d.input(tap(Key::Escape));
    d.hud.panel = Some(Panel::Sites);
    click(&mut d, "Start this place fresh");
    click(&mut d, "Start fresh");
    assert_eq!(d.field.report.epoch, epoch + 1);
    assert_eq!(d.hud.panel, None);
}

#[test]
fn the_panel_opens_where_the_player_is() {
    let mut d = Driver::on("divide");
    let hall = MAPS.iter().find(|m| m.key == "hall").unwrap();
    let last = hall.sites.last().unwrap();
    (d.game.desk.map, d.game.desk.site) = (hall, last);
    d.hud.panel = Some(Panel::Sites);
    d.reads(vec![], [1280, 720]);
    let seen = d.reads(vec![], [1280, 720]);
    // In the list, and not only in the name of the place above it.
    assert_eq!(
        seen.iter().filter(|s| *s == last.label).count(),
        2,
        "{seen:?}"
    );
}
#[test]
fn a_player_sees_from_the_start_how_to_get_out_and_what_they_play() {
    let mut d = Driver::on("lake");
    for size in [[1440, 900], [640, 360]] {
        let seen = d.reads(vec![], size);
        assert!(seen.iter().any(|s| s == "Get out and walk"), "{seen:?}");
        assert!(
            seen.iter().any(|s| s.starts_with(stamp::VERSION)),
            "{seen:?}"
        );
    }
    d.input(tap(Key::E));
    d.advance();
    d.show();
    let near = d.game.desk.near.expect("the pickup they got out of");
    let seen = d.reads(vec![], SIZE);
    assert!(
        seen.contains(&format!("Get into the {}", near.label.to_lowercase())),
        "{seen:?}"
    );
}
/// Where the sun rises is east, and at noon it stands in the south.
#[test]
fn the_compass_agrees_with_the_sun() {
    let site = oxel_ground::sky::Site::default();
    for (way, wanted) in [
        ([0., 0., 1.], 0.),
        ([1., 0., 0.], 90.),
        ([0., 0., -1.], 180.),
        ([-1., 0., 0.], 270.),
    ] {
        // East, up and north, as the sky counts.
        let [x, _, z] = site.axes(way);
        let seen = bearing(x.atan2(z));
        let off = (seen - wanted + 180.).rem_euclid(360.) - 180.;
        assert!(off.abs() < 1e-6, "{way:?} reads {seen}");
    }
}

/// Leave room for the worker's back between the nuts and the camera,
/// both when starting here and after walking up to the bench.
#[test]
fn the_bench_keeps_the_worker_out_of_the_sightline() {
    for site in ["wheel", "flange"] {
        let mut d = Driver::with(&["--map", "hall", "--site", site]);
        for returning in [false, true] {
            if returning {
                for leaving in [true, false] {
                    d.input(tap(Key::E));
                    d.advance();
                    d.show();
                    assert_eq!(d.game.here().card.is_person(), leaving);
                    for _ in 0..40 {
                        d.advance();
                        d.show();
                    }
                }
            } else {
                d.advance();
                d.show();
            }
            assert_eq!(d.game.here().card.key, site);
            let camera = &d.game.desk.camera;
            let worker = d.game.crafts.iter().find(|c| c.card.is_person()).unwrap();
            let [x, _, z] = worker.at.relative_to(camera.target);
            let [dx, _, dz] = camera.eye().relative_to(camera.target);
            let clear = (dx * z - dz * x).abs() / dx.hypot(dz);
            assert!(
                clear > 0.4,
                "{site}, returning {returning}, only {clear} m clear"
            );
        }
    }
}

#[test]
fn the_bench_marks_the_selected_fastener() {
    for (site, count) in [("wheel", 5), ("flange", 8)] {
        let mut d = Driver::with(&["--map", "hall", "--site", site]);
        for expected in 0..count {
            if expected > 0 {
                d.input(vec![key(Key::A, Key::A, true, Modifiers::NONE)]);
            }
            d.advance();
            d.show();
            let dots = &d.game.here().dots;
            assert_eq!(dots.len(), count, "{site} bolt circle");
            assert_eq!(dots.iter().filter(|d| d.chosen).count(), 1);
            assert!(dots[expected].chosen, "{site} nut {expected}");
            d.input(vec![key(Key::A, Key::A, false, Modifiers::NONE)]);
            d.advance();
            d.show();
        }
    }
}

/// The dashboard and the keys, for everything one can be in.
#[test]
fn every_craft_has_a_dashboard_that_can_be_read() {
    for (map, site, craft) in [
        ("divide", "route", "pickup"),
        ("lake", "slip", "crate"),
        ("lake", "slip", "boat"),
        ("hall", "wheel", "wheel"),
        ("hall", "flange", "flange"),
    ] {
        let mut d = Driver::with(&["--map", map, "--site", site, "--craft", craft]);
        for _ in 0..3 {
            d.advance();
        }
        d.show();
        let card = d.game.desk.craft;
        assert_eq!(card.key, craft);
        let pixels = Easel::new(&mut d).draw(&mut d);
        keep(&format!("dash-{craft}"), pixels);
        let sizes = [[1440, 900], [1280, 720], [960, 540], [800, 480]];
        for size in sizes.into_iter().chain(card.bench.then_some([620, 550])) {
            texts(&mut d, size);
            let all = texts(&mut d, size);
            let has = |word: &str| all.iter().any(|(t, _)| t.contains(word));
            let engine = d.game.crafts[d.game.helm].engine.is_some();
            assert_eq!(has("rpm"), engine, "{craft} at {size:?}: {all:?}");
            assert_ne!(has("km/h"), card.bench, "{craft} at {size:?}: {all:?}");
            assert_eq!(has("LOW"), card.switched_by(Key::L), "{craft} at {size:?}");
            if card.bench {
                assert!(card.stick.iter().all(|s| has(s)), "{all:?}");
            }
            // At the lower edge every text is whole, and no panel lies on another one.
            let out = frame(&mut d, vec![], size);
            let low = size[1] as f32 - 125.;
            let mut panels: Vec<Rect> = vec![];
            for s in &out.shapes {
                match &s.shape {
                    Shape::Text(line) => {
                        let whole = line.visual_bounding_rect();
                        assert!(
                            whole.top() < low || s.clip_rect.expand(0.5).contains_rect(whole),
                            "{:?} is cut in {craft} at {size:?}",
                            line.galley.text()
                        );
                    }
                    Shape::Rect(r) if r.fill == glass() => {
                        for other in &panels {
                            assert!(
                                !r.rect.intersect(*other).is_positive(),
                                "{:?} on {other:?} in {craft} at {size:?}",
                                r.rect
                            );
                        }
                        panels.push(r.rect);
                    }
                    _ => {}
                }
            }
            assert!(panels.len() > 2, "{craft} at {size:?}");
            out.drop_without_applying_deltas();
            for (i, (a, r)) in all.iter().enumerate() {
                for (b, s) in &all[..i] {
                    let both = r.shrink(1.).intersect(s.shrink(1.));
                    assert!(
                        !both.is_positive(),
                        "{a:?} lies on {b:?} in {craft} at {size:?}"
                    );
                }
            }
        }
    }
}
/// The keys of the switches are free where a craft has none.
#[test]
fn a_switch_works_only_where_there_is_one() {
    for (map, craft, works) in [("divide", "pickup", true), ("lake", "boat", false)] {
        let mut d = Driver::with(&["--map", map, "--craft", craft]);
        let before = d.game.desk.control.low_gear;
        d.input(tap(Key::L));
        let turned = d.game.desk.control.low_gear != before;
        assert_eq!(turned, works, "{craft}");
    }
}

/// The view goes over from the pickup to somebody who stands close beside it.
#[test]
fn getting_out_the_view_neither_dives_nor_leaps() {
    let mut d = Driver::with(&["--map", "lake", "--site", "slip"]);
    let mut eye = None;
    for tick in 0..180 {
        d.input(if tick == 30 { tap(Key::E) } else { vec![] });
        d.advance();
        d.show();
        let view = d.game.view();
        assert!(view.range > 1.3, "{} m at {tick}", view.range);
        let now = view.eye();
        let way = eye.map_or([0.; 3], |last| now.relative_to(last));
        let way = way.iter().map(|w| w * w).sum::<f64>().sqrt();
        assert!(way < 1., "a leap of {way} m at {tick}");
        eye = Some(now);
    }
    assert!(d.game.desk.craft.is_person());
}
/// What each key does and what each button does, side by side where there is room.
#[test]
fn the_controls_can_be_read_in_every_craft_with_a_gamepad_too() {
    for (map, craft) in [
        ("divide", "pickup"),
        ("divide", "sixwheeler"),
        ("lake", "lander"),
        ("grounds", "person"),
    ] {
        let mut d = Driver::with(&["--map", map, "--craft", craft]);
        let (pad, what) = (0, crate::pad::What::Comes);
        d.game.desk.pads.queue(crate::pad::Event { pad, what });
        d.input(tap(Key::F1));
        let pixels = Easel::new(&mut d).draw(&mut d);
        keep(&format!("controls-{craft}"), pixels);
        for (size, used) in [
            ([1440, 900], false),
            ([800, 480], false),
            ([640, 480], false),
            ([640, 480], true),
        ] {
            if used {
                // It takes the place of the keys only once somebody plays with it.
                let what = crate::pad::What::Moves(crate::pad::Axis::RightX, 0.5);
                d.game.desk.pads.queue(crate::pad::Event { pad, what });
                texts(&mut d, size);
            }
            let guides = panels::guides(&d.game.desk, size[0] as f32 - 40.);
            let both = size[0] > 700;
            assert_eq!(
                guides.len(),
                if both { 2 } else { 1 },
                "{craft} at {size:?}"
            );
            assert_eq!(guides[0].0, if used { "Gamepad" } else { "Controls" });
            texts(&mut d, size);
            let all = texts(&mut d, size);
            let lines = guides.iter().flat_map(|g| &g.1);
            for (what, with) in lines {
                let under = |t: &Rect| all.iter().any(|(s, r)| s == what && r.intersects(*t));
                let free = all.iter().filter(|t| t.0 == *with).all(|t| !under(&t.1));
                assert!(free, "{with:?} lies on {what:?} in {craft} at {size:?}");
                let row = all.iter().filter(|t| t.0 == *what).any(|name| {
                    all.iter().any(|t| {
                        // Of its own column, and not under the name.
                        let gap = t.1.left() - name.1.right();
                        let level = (t.1.center().y - name.1.center().y).abs() < 5.;
                        t.0 == *with && level && gap > 4. && gap < 300.
                    })
                });
                assert!(row, "{what:?} with {with:?} in {craft} at {size:?}");
            }
        }
    }
}
#[test]
fn both_pedals_work_at_once() {
    let mut d = Driver::new();
    let press = |k| key(k, k, true, Modifiers::NONE);
    d.input(vec![press(Key::W), press(Key::S)]);
    let c = d.advance().unwrap();
    assert!(c.throttle == 1. && c.handbrake && !c.brake, "{c:?}");
    d.input(vec![
        key(Key::S, Key::S, false, Modifiers::NONE),
        press(Key::Space),
    ]);
    d.advance();
    let c = d.advance().unwrap();
    assert!(c.throttle == 1. && !c.handbrake && c.brake, "{c:?}");
}

#[test]
fn telemetry_shows_frame_times_and_a_reset_on_small_screens() {
    let mut d = Driver::on("grounds");
    d.input(tap(Key::Tab));
    for size in [SIZE, [1280, 720], [640, 400]] {
        let labels = d.reads(vec![], size);
        for name in [
            "Reset", "Mean", "Median", "p95", "p99", "Worst", "Frame", "Step CPU", "Draw CPU",
            "GPU",
        ] {
            assert!(
                labels.iter().any(|s| s == name),
                "missing {name} at {size:?}: {labels:?}"
            );
        }
    }
}

#[test]
fn telemetry_button_and_key_start_a_fresh_clock_without_resetting_the_world() {
    use std::time::{Duration, Instant};
    let mut d = Driver::on("grounds");
    d.input(tap(Key::Tab));
    let epoch = d.field.report.epoch;
    for keyboard in [true, false] {
        let t = &mut d.game.desk.timings;
        let now = Instant::now();
        for dt in [0, 33] {
            t.present(
                now + Duration::from_millis(dt),
                Default::default(),
                3.,
                ("Draw", 3.),
            );
        }
        assert_eq!(t.stats().frame_ms.samples, 1);
        if keyboard {
            d.input(tap(Key::F3));
        } else {
            let pos = texts(&mut d, SIZE)
                .into_iter()
                .find(|(s, _)| s == "Reset")
                .unwrap()
                .1
                .center();
            for pressed in [true, false] {
                d.input(vec![
                    Event::PointerMoved(pos),
                    Event::PointerButton {
                        pos,
                        pressed,
                        button: PointerButton::Primary,
                        modifiers: Modifiers::NONE,
                    },
                ]);
            }
        }
        assert_eq!(d.game.desk.timings.stats().frame_ms.samples, 0);
        assert_eq!(d.field.report.epoch, epoch);
        assert_eq!(d.hud.panel, Some(Panel::Telemetry));
    }
}
