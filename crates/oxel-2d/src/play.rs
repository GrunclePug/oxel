//! The window: real time and input in, pictures out.

use std::path::PathBuf;
use std::sync::Arc;
use std::time::Duration;

use anyhow::{Context as _, anyhow};
use oxel_app::Session;
use oxel_audio::Bus;
use oxel_core::Game;
use oxel_input::bindings::{Input, KeyCode, MouseButton};
use oxel_render::{AdapterChoice, Gpu};
use oxel_tiles::Aim;
use oxel_tiles::glam::Vec2;
use oxel_ui::UiEvent;
use oxel_window::Screen;
use winit::dpi::PhysicalSize;
use winit::event::{ElementState, MouseScrollDelta, WindowEvent};
use winit::event_loop::{ActiveEventLoop, EventLoop};
use winit::keyboard::PhysicalKey;
use winit::window::{Fullscreen, Window};

use crate::frame::View;
use crate::menu::{Saved, Shell, Wish};
use crate::options::{Options, Settings};
use crate::painter::Painter;
use crate::scene::{ActionOf, Client, Scene, Stage};
use crate::worlds::World;

/// The longest a frame may advance the game. A longer stall slows it down
/// instead of making it jump.
const MAX_STALL: Duration = Duration::from_millis(66);
/// Just under one tick, so that one call to `advance` runs at most one.
const SLICE: Duration = Duration::from_nanos(16_666_666);

/// Plays `session` in a window until it ends or the player quits, and hands it
/// back. `world` saves it on the way.
pub(crate) fn run<S: Scene>(
    mut session: Session<S::Game>,
    client: &Client<ActionOf<S>>,
    adapter: &AdapterChoice,
    zoom: Option<u32>,
    world: Option<World>,
) -> (anyhow::Result<()>, Session<S::Game>) {
    let mut start = || {
        let art = client.art().context("read the sheet")?;
        listen(&mut session, client)?;
        let stage = Stage::<S>::new(client, art, &session)?;
        let events = EventLoop::new().context("connect to the display")?;
        anyhow::Ok((stage, events))
    };
    let (stage, events) = match start() {
        Ok(ready) => ready,
        Err(e) => return (Err(e), session),
    };
    let (settings, path) = Settings::open(client.name);
    let mut app = App {
        session,
        client,
        adapter,
        stage,
        written: settings.clone(),
        applied: None,
        settings,
        path,
        world,
        zoom,
        glass: None,
        seen: None,
        cursor: None,
        alpha: 1.0,
        pause: None,
        pressed: Vec::new(),
        latched: Vec::new(),
        away: false,
        quit: false,
        error: None,
    };
    app.tell();
    let result = oxel_window::run(events, &mut app).context("run the event loop");
    app.keep_settings();
    if let Some(world) = &mut app.world {
        // A session that failed may be half way through a tick.
        if app.error.is_none() {
            world.save(&app.session);
        }
        world.wait();
    }
    (app.error.map_or(result, Err), app.session)
}

/// Gives the session its sounds, and a device where the build has one.
fn listen<G: Game>(session: &mut Session<G>, client: &Client<G::Action>) -> anyhow::Result<()> {
    let bank = (client.sounds)().context("build the sound bank")?;
    if bank.is_empty() {
        return Ok(());
    }
    #[cfg(feature = "audio-device")]
    match oxel_app::device::DeviceOutput::open() {
        Ok(output) => {
            session.set_output(bank, output);
            return Ok(());
        }
        Err(e) => log::warn!("audio unavailable, continuing silently: {e:#}"),
    }
    session.set_sounds(bank);
    Ok(())
}

/// The window and what draws into it.
struct Glass {
    screen: Screen,
    format: wgpu::TextureFormat,
    painter: Painter,
    gpu: Gpu,
}

/// Where a pause is.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Pause {
    /// Its menu hasn't been drawn yet.
    New,
    Open,
}

struct App<'a, S: Scene> {
    session: Session<S::Game>,
    client: &'a Client<ActionOf<S>>,
    adapter: &'a AdapterChoice,
    stage: Stage<S>,
    settings: Settings<ActionOf<S>, S::Options>,
    /// The settings as they are in their file.
    written: Settings<ActionOf<S>, S::Options>,
    /// The options in effect, and whether another window has the keyboard.
    applied: Option<(Options<ActionOf<S>>, bool)>,
    path: Option<PathBuf>,
    world: Option<World>,
    /// The zoom from the command line, which wins until the player picks one.
    zoom: Option<u32>,
    glass: Option<Glass>,
    /// The view of the last picture, which is what the cursor points into.
    seen: Option<View>,
    cursor: Option<Vec2>,
    alpha: f64,
    pause: Option<Pause>,
    /// What went down since the menu was last drawn.
    pressed: Vec<Input>,
    /// Inputs that hold their action until they are pressed again.
    latched: Vec<Input>,
    /// Whether another window has the keyboard.
    away: bool,
    quit: bool,
    error: Option<anyhow::Error>,
}

impl<S: Scene> App<'_, S> {
    fn open(&self, events: &ActiveEventLoop) -> anyhow::Result<Glass> {
        let attributes = Window::default_attributes()
            .with_title(self.client.name)
            .with_inner_size(PhysicalSize::new(1280, 720))
            .with_fullscreen(fullscreen(self.settings.runner.fullscreen));
        let window = Arc::new(events.create_window(attributes).context("create window")?);
        let instance = Gpu::instance();
        let surface = instance
            .create_surface(Arc::clone(&window))
            .context("create surface")?;
        let gpu = Gpu::open(instance, self.adapter, Some(&surface)).context("open GPU")?;
        log::info!("adapter: {}", gpu.describe());
        let caps = surface.get_capabilities(&gpu.adapter);
        let plain = caps
            .formats
            .iter()
            .copied()
            .find(wgpu::TextureFormat::is_srgb)
            .or_else(|| caps.formats.first().copied())
            .ok_or_else(|| anyhow!("the surface supports no formats on this adapter"))?;
        let format = plain.add_srgb_suffix();
        let config = wgpu::SurfaceConfiguration {
            usage: wgpu::TextureUsages::RENDER_ATTACHMENT,
            format: plain,
            color_space: wgpu::SurfaceColorSpace::Auto,
            width: 1,
            height: 1,
            desired_maximum_frame_latency: 2,
            present_mode: present_mode(self.settings.runner.vsync),
            alpha_mode: wgpu::CompositeAlphaMode::Auto,
            view_formats: if format == plain {
                Vec::new()
            } else {
                vec![format]
            },
        };
        let mut screen = Screen::new(window, &gpu.instance, &gpu.device, surface, config);
        let painter = Painter::new(&gpu, &self.stage.art, &self.stage.font, format);
        screen.reset();
        screen.window.request_redraw();
        Ok(Glass {
            screen,
            format,
            painter,
            gpu,
        })
    }

    /// Runs the ticks that `elapsed` makes due, one at a time, so that the
    /// scene follows each and each knows where the pointer is.
    fn advance(&mut self, elapsed: Duration) -> anyhow::Result<()> {
        let mut left = elapsed.min(MAX_STALL);
        while !left.is_zero() {
            let slice = left.min(SLICE);
            left -= slice;
            let tick = self.session.ticks();
            // Movement that waits for a tick replaces what waited before it.
            let turn = self.turn();
            self.session.motion(f64::from(turn.x), f64::from(turn.y));
            self.alpha = self.session.advance(slice)?;
            if self.session.ticks() == tick {
                self.session.motion(-f64::from(turn.x), -f64::from(turn.y));
            } else {
                let runner = self.session.runner();
                self.stage.scene.tick(&runner.game, &runner.sim);
            }
        }
        Ok(())
    }

    /// The look counts that would bring the game's aim to the cursor.
    fn turn(&self) -> Aim {
        let runner = self.session.runner();
        let pointer = self.stage.scene.pointer(&runner.game, &runner.sim);
        let (Some(pointer), Some(view), Some(cursor)) = (pointer, self.seen, self.cursor) else {
            return Aim::default();
        };
        let want = Aim::from_offset(view.to_world(cursor) - pointer.from);
        Aim {
            x: want.x.saturating_sub(pointer.aim.x),
            y: want.y.saturating_sub(pointer.aim.y),
        }
    }

    fn redraw(&mut self) -> anyhow::Result<()> {
        let Some(glass) = &mut self.glass else {
            return Ok(());
        };
        let (_, elapsed) = glass.screen.tick();
        let size = glass.screen.size();
        if self.pause.is_none() {
            self.unlatch();
            self.advance(elapsed)?;
            let tick = self.session.ticks();
            let minutes = self.settings.runner.autosave;
            if let Some(world) = &mut self.world
                && world.due(tick, minutes)
            {
                world.save(&self.session);
            }
        }
        if let Some(world) = &mut self.world {
            world.check();
        }
        let zoom = self.zoom_for(size.1);
        let view = self.stage.view(&self.session, self.alpha, size, zoom);
        self.seen = Some(view);
        let Some(glass) = &mut self.glass else {
            return Ok(());
        };
        let Some(image) = glass.screen.acquire()? else {
            return Ok(());
        };
        let target = image.texture.create_view(&wgpu::TextureViewDescriptor {
            format: Some(glass.format),
            ..Default::default()
        });
        let mut shell = Shell {
            runner: &mut self.settings.runner,
            game: &mut self.settings.game,
            bindings: &self.client.bindings,
            opened: self.pause == Some(Pause::New),
            pressed: &self.pressed,
            elapsed: elapsed.min(MAX_STALL).as_secs_f32(),
            saved: self.world.as_ref().map_or(Saved::Never, World::saved),
            zoom,
            sounds: Vec::new(),
            wish: None,
        };
        let paused = self.pause.is_some();
        self.stage.draw(
            &self.session,
            self.alpha,
            view,
            |scene, game, sim, hud| {
                if paused {
                    scene.paused(game, sim, hud, &mut shell);
                }
            },
            |frame, ui| glass.painter.paint(&glass.gpu, &target, frame, ui),
        );
        let (wish, sounds) = (shell.wish, shell.sounds);
        glass.screen.present(&glass.gpu.queue, image);
        for command in self.stage.ui.take_commands() {
            self.session.command(command);
        }
        if paused {
            self.session.idle(elapsed.min(MAX_STALL), sounds);
            self.pressed.clear();
            self.pause = Some(Pause::Open);
            self.tell();
            // A zoom picked in the menu replaces the command line's.
            if self.settings.runner.zoom != self.written.runner.zoom {
                self.zoom = None;
            }
        }
        match wish {
            Some(Wish::Resume) => {
                self.pause = None;
                self.keep_settings();
            }
            Some(Wish::Quit) => self.quit = true,
            None => {}
        }
        self.apply()
    }

    /// Tells the scene the options and keys.
    fn tell(&mut self) {
        let keys = self.settings.runner.table(&self.client.bindings);
        self.stage.scene.set_options(&self.settings.game, &keys);
    }

    fn zoom_for(&self, height: u32) -> u32 {
        let picked = self.zoom.or(self.settings.runner.zoom);
        picked.map_or_else(
            || self.client.zoom(height, &self.stage.art),
            |zoom| zoom.clamp(1, 16),
        )
    }

    /// Stops the game, saves it and shows the menu.
    fn stop(&mut self) {
        if self.pause.is_none() {
            self.pause = Some(Pause::New);
            self.pressed.clear();
            self.let_go();
            if let Some(world) = &mut self.world {
                world.save(&self.session);
            }
        }
    }

    fn let_go(&mut self) {
        self.latched.clear();
        self.session.release_all();
    }

    /// Writes the settings if they changed.
    fn keep_settings(&mut self) {
        if self.settings == self.written {
            return;
        }
        if let Some(path) = &self.path
            && let Err(e) = self.settings.write(path)
        {
            log::error!("the settings aren't saved: {e:#}");
        }
        self.written = self.settings.clone();
    }

    /// Puts the options into effect if they changed.
    fn apply(&mut self) -> anyhow::Result<()> {
        let now = &self.settings.runner;
        let before = self.applied.as_ref().map(|(before, _)| before);
        if self
            .applied
            .as_ref()
            .is_some_and(|(before, away)| before == now && *away == self.away)
        {
            return Ok(());
        }
        if before.is_none_or(|before| before.keys != now.keys) && self.session.is_live() {
            self.session.rebind(&now.table(&self.client.bindings))?;
        }
        let silent = self.away && now.mute_away;
        let volume = if silent { 0.0 } else { now.volume };
        for (bus, gain) in [
            (None, volume),
            (Some(Bus::Sfx), now.effects),
            (Some(Bus::Ambient), now.ambience),
            (Some(Bus::Music), now.music),
        ] {
            self.session.set_volume(bus, gain.clamp(0.0, 1.0));
        }
        if let Some(glass) = &mut self.glass {
            if before.is_some_and(|before| before.fullscreen != now.fullscreen) {
                let window = &glass.screen.window;
                window.set_fullscreen(fullscreen(now.fullscreen));
            }
            glass.screen.set_present_mode(present_mode(now.vsync));
        }
        self.applied = Some((now.clone(), self.away));
        Ok(())
    }

    /// Passes an input on to the game.
    fn play(&mut self, input: Input, down: bool) {
        let game = &self.session.runner().game;
        let table = self.settings.runner.table(&self.client.bindings);
        let latches = table
            .iter()
            .filter(|(_, inputs)| inputs.contains(&input))
            .any(|(&action, _)| self.stage.scene.latches(game, action));
        let held = self.latched.iter().position(|&latched| latched == input);
        match held {
            Some(index) if down => {
                self.latched.remove(index);
                self.session.input(input, false);
            }
            // The button came up, but its action goes on.
            Some(_) => {}
            None => {
                if latches && down {
                    self.latched.push(input);
                }
                self.session.input(input, down);
            }
        }
    }

    /// Lets go of latched inputs that the game no longer wants held.
    fn unlatch(&mut self) {
        if self.latched.is_empty() {
            return;
        }
        let game = &self.session.runner().game;
        let table = self.settings.runner.table(&self.client.bindings);
        let scene = &self.stage.scene;
        let latches = |input: &Input| {
            table
                .iter()
                .any(|(&act, inputs)| inputs.contains(input) && scene.latches(game, act))
        };
        let (keep, drop) = self.latched.iter().partition(|&input| latches(input));
        self.latched = keep;
        let drop: Vec<Input> = drop;
        for input in drop {
            self.session.input(input, false);
        }
    }

    fn key(&mut self, code: KeyCode, down: bool) {
        if self.pause.is_some() && down {
            self.pressed.push(Input::Key(code));
            return;
        }
        let taken = || {
            let table = self.settings.runner.table(&self.client.bindings);
            table.values().flatten().any(|&i| i == Input::Key(code))
        };
        match code {
            KeyCode::Escape if down => match self.stage.scene.escape(&self.session.runner().game) {
                Some(command) => self.session.command(command),
                None => self.stop(),
            },
            KeyCode::Minus | KeyCode::Equal if down && !taken() => {
                let now = self.zoom_for(self.seen.map_or(720, |view| view.size.1));
                let step = if code == KeyCode::Equal { 1 } else { -1 };
                self.zoom = None;
                self.settings.runner.zoom = Some(now.saturating_add_signed(step).clamp(1, 16));
            }
            // A key let go during a pause must not stay held after it.
            _ => self.play(Input::Key(code), down),
        }
    }

    fn button(&mut self, button: MouseButton, down: bool) {
        let paused = self.pause.is_some();
        if paused && down {
            self.pressed.push(Input::Mouse(button));
        }
        let on_ui = paused || self.stage.ui.pointer_over_ui();
        if button == MouseButton::Left && (on_ui || !down) {
            self.stage.ui.on_event(&UiEvent::Primary(down));
        }
        if button == MouseButton::Right && on_ui && down {
            self.stage.ui.on_event(&UiEvent::Secondary);
        }
        if !on_ui || !down {
            self.play(Input::Mouse(button), down);
        }
    }
}

impl<S: Scene> oxel_window::Client for App<'_, S> {
    fn open_window(&mut self, events: &ActiveEventLoop) {
        if self.glass.is_some() || self.error.is_some() {
            return;
        }
        match self.open(events) {
            Ok(glass) => self.glass = Some(glass),
            Err(e) => self.failed(events, e),
        }
    }

    fn screen(&mut self) -> Option<&mut Screen> {
        self.glass.as_mut().map(|glass| &mut glass.screen)
    }

    fn failed(&mut self, events: &ActiveEventLoop, error: anyhow::Error) {
        self.error.get_or_insert(error);
        events.exit();
    }

    fn input(&mut self, events: &ActiveEventLoop, event: WindowEvent) {
        match event {
            WindowEvent::CloseRequested => events.exit(),
            WindowEvent::Focused(false) => {
                self.away = true;
                self.let_go();
                if self.settings.runner.pause_away {
                    self.stop();
                }
            }
            WindowEvent::Focused(true) => self.away = false,
            WindowEvent::CursorMoved { position, .. } => {
                let at = Vec2::new(position.x as f32, position.y as f32);
                self.cursor = Some(at);
                self.stage.ui.on_cursor(at.x, at.y);
            }
            WindowEvent::CursorLeft { .. } => self.stage.ui.on_cursor_left(),
            WindowEvent::ModifiersChanged(keys) => {
                self.stage.ui.set_shift(keys.state().shift_key());
            }
            WindowEvent::MouseWheel { delta, .. } => {
                let notches = match delta {
                    MouseScrollDelta::LineDelta(_, y) => y,
                    MouseScrollDelta::PixelDelta(by) => (by.y / 20.0) as f32,
                };
                if self.pause.is_some() && notches != 0.0 {
                    self.pressed.push(Input::Wheel(notches > 0.0));
                }
                if self.pause.is_some() || self.stage.ui.pointer_over_ui() {
                    self.stage.ui.on_scroll(notches);
                } else if notches != 0.0 {
                    let count = notches.abs().round().clamp(1.0, 16.0) as u32;
                    self.session.wheel(notches > 0.0, count);
                }
            }
            WindowEvent::KeyboardInput {
                event,
                is_synthetic,
                ..
            } => {
                let down = event.state == ElementState::Pressed;
                if let PhysicalKey::Code(code) = event.physical_key
                    && !event.repeat
                    && !(is_synthetic && down)
                {
                    self.key(code, down);
                }
            }
            WindowEvent::MouseInput { state, button, .. } => {
                self.button(button, state == ElementState::Pressed);
            }
            _ => {}
        }
    }

    fn redraw(&mut self, events: &ActiveEventLoop) {
        if self.error.is_some() {
            return;
        }
        match App::redraw(self) {
            Ok(()) if self.quit || self.session.finished() => events.exit(),
            Ok(()) => {}
            Err(e) => self.failed(events, e),
        }
    }
}

/// The whole screen the window is on, without changing the screen's mode.
fn fullscreen(on: bool) -> Option<Fullscreen> {
    on.then_some(Fullscreen::Borderless(None))
}

fn present_mode(vsync: bool) -> wgpu::PresentMode {
    if vsync {
        wgpu::PresentMode::Fifo
    } else {
        wgpu::PresentMode::AutoNoVsync
    }
}
