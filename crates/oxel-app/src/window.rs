//! `play` and `replay`: the window, the surface and the pointer.
//!
//! Everything that decides what the game sees lives in [`Session`]; this module
//! only turns winit events into session calls and presents frames.

use std::sync::Arc;
use std::time::{Duration, Instant};

use anyhow::{Context, anyhow};
use oxel_core::{Game, Snapshot};
use oxel_render::{AdapterChoice, Gpu, RenderConfig, RenderState, Renderer, UiDrawList};
use winit::application::ApplicationHandler;
use winit::dpi::PhysicalSize;
use winit::event::{DeviceEvent, DeviceId, ElementState, WindowEvent};
use winit::event_loop::{ActiveEventLoop, ControlFlow, EventLoop};
use winit::keyboard::PhysicalKey;
use winit::window::{CursorGrabMode, Window, WindowId};

use crate::Client;
use crate::boot::{Boot, Poll, Start};
use crate::cli::Resolution;
use crate::pause::{PauseAction, PauseMenu};
use crate::profile::Profile;
use crate::router::{Route, Router};
use crate::saves::{self, Autosave, MenuAction, QUICKSAVE, SaveManager, SaveMenu};
use crate::session::Session;
use crate::terrain::TerrainEnv;
use crate::ui::{UiContext, UiState};

/// How a windowed run is set up.
pub(crate) struct Options<'a> {
    pub res: Resolution,
    pub adapter: &'a AdapterChoice,
    /// The lighting tier the device opens for.
    pub tier: oxel_render::Tier,
    pub water_debug: oxel_render::WaterDebug,
    /// Whether input is live (the pointer is captured) or replayed.
    pub live: bool,
    /// Where the pause menu stores the player's settings; `None` keeps them for this run.
    pub settings: Option<std::path::PathBuf>,
}

/// Runs the session `start` makes in a window until it finishes or the
/// player quits. A game with terrain gets its window at once: the terrain
/// hook runs on its own thread while the window draws a loading frame and
/// handles events, and the session starts when the terrain is ready. With
/// `profile`, collects stage timings into it. Returns how the run ended and
/// the session, if it started.
pub(crate) fn run<'a, G: Game>(
    start: Start<'a, G>,
    client: &'a Client<G::Action>,
    options: &'a Options<'a>,
    profile: Option<&'a mut Profile>,
) -> (anyhow::Result<()>, Option<Session<G>>) {
    let boot = match Boot::new(client.terrain, || TerrainEnv::for_game(client.name), start) {
        Ok(boot) => boot,
        Err(e) => return (Err(e), None),
    };
    let event_loop = match EventLoop::new().context("connect to the display") {
        Ok(event_loop) => event_loop,
        Err(e) => return (Err(e), boot.into_session()),
    };
    // Redraw requests drive the loop; FIFO presentation paces it.
    event_loop.set_control_flow(ControlFlow::Wait);
    let mut ui = UiContext::new();
    ui.set_theme(client.ui_theme);
    let mut app = App {
        client,
        options,
        boot,
        focus: Default::default(),
        router: Router::new(options.live),
        ui,
        profile,
        view: None,
        error: None,
        fps_counter: FpsCounter::new(),
        saves: None,
        autosave: None,
        menu: None,
        writing: None,
        status: None,
        pause: None,
        halves: halves_of(client.canvas, options.res),
        terrain: None,
        screen_cursor: false,
        prev_wants_cursor: false,
        cursor_mouse: CursorMouseState::default(),
    };
    // A game without terrain has its session already; one with terrain
    // sets up its saves when the session starts.
    app.start_saves();
    let result = event_loop.run_app(&mut app).context("run event loop");
    app.finish_write();
    let result = match (result, app.error) {
        (_, Some(e)) | (Err(e), None) => Err(e),
        (Ok(()), None) => Ok(()),
    };
    (result, app.boot.into_session())
}

struct FpsCounter {
    frames: u32,
    accumulated: Duration,
    fps: f32,
    last_frame_ms: f32,
}

impl FpsCounter {
    fn new() -> Self {
        Self {
            frames: 0,
            accumulated: Duration::ZERO,
            fps: 60.0,
            last_frame_ms: 16.67,
        }
    }

    fn update(&mut self, elapsed: Duration) {
        self.frames += 1;
        self.accumulated += elapsed;
        let ms = elapsed.as_secs_f32() * 1000.0;
        self.last_frame_ms = ms;
        if self.accumulated >= Duration::from_millis(500) {
            let secs = self.accumulated.as_secs_f32();
            if secs > 0.0 {
                self.fps = (f64::from(self.frames) / f64::from(secs)) as f32;
            }
            self.frames = 0;
            self.accumulated = Duration::ZERO;
        }
    }
}

struct App<'a, G: Game> {
    client: &'a Client<G::Action>,
    options: &'a Options<'a>,
    boot: Boot<'a, G>,
    focus: oxel_input::router::Focus,
    router: Router,
    ui: UiContext,
    profile: Option<&'a mut Profile>,
    view: Option<View>,
    error: Option<anyhow::Error>,
    fps_counter: FpsCounter,
    /// The save directory, in live play.
    saves: Option<SaveManager>,
    autosave: Option<Autosave>,
    /// The save menu, while it is open.
    menu: Option<SaveMenu>,
    /// The autosave being written in the background.
    writing: Option<std::thread::JoinHandle<anyhow::Result<std::path::PathBuf>>>,
    /// A short message for the player, and the frames it still shows for.
    status: Option<(String, u32)>,
    /// The pause menu, while it is open; the simulation stands still meanwhile.
    pause: Option<PauseMenu>,
    /// The canvas drawn now, in halves of the game's 1x canvas.
    halves: u32,
    /// The terrain the renderer draws, kept to hand a rebuilt renderer.
    terrain: Option<oxel_render::Terrain>,
    /// Cursor mode is on because a game screen asked for it, not the player.
    screen_cursor: bool,
    /// Last frame's `wants_cursor` value, so screens toggle cursor mode on open/close
    /// transitions without fighting manual `Ctrl` toggles while a screen stays open.
    prev_wants_cursor: bool,
    /// Tracks paired mouse presses in non-blocking cursor mode so clicks over UI
    /// stay in UI while clicks outside UI still drive gameplay.
    cursor_mouse: CursorMouseState,
}

#[derive(Default)]
struct CursorMouseState {
    left_in_ui: bool,
    left_in_game: bool,
    right_in_ui: bool,
    right_in_game: bool,
}

impl CursorMouseState {
    fn route(
        &mut self,
        router: &mut Router,
        button: crate::MouseButton,
        down: bool,
        over_ui: bool,
        dragging: bool,
    ) -> Route {
        if !down {
            if button == crate::MouseButton::Left {
                if self.left_in_ui {
                    self.left_in_ui = false;
                    return Route::ui_button(button, false);
                }
                if self.left_in_game {
                    self.left_in_game = false;
                    return Route::Game(crate::Input::Mouse(button), false);
                }
            } else if button == crate::MouseButton::Right {
                if self.right_in_ui {
                    self.right_in_ui = false;
                    return Route::ui_button(button, false);
                }
                if self.right_in_game {
                    self.right_in_game = false;
                    return Route::Game(crate::Input::Mouse(button), false);
                }
            }
        }
        if router.cursor() && !router.is_ui_focused() && down {
            if button == crate::MouseButton::Left {
                if over_ui || dragging {
                    self.left_in_ui = true;
                    return Route::ui_button(button, true);
                }
                self.left_in_game = true;
                return Route::Game(crate::Input::Mouse(button), true);
            }
            if button == crate::MouseButton::Right && over_ui {
                self.right_in_ui = true;
                return Route::ui_button(button, true);
            }
        }
        let route = router.button(button, down);
        if down && matches!(route, Route::Game(crate::Input::Mouse(_), true)) {
            match button {
                crate::MouseButton::Left => self.left_in_game = true,
                crate::MouseButton::Right => self.right_in_game = true,
                _ => {}
            }
        }
        route
    }

    fn clear_all(&mut self) -> (bool, bool) {
        let game = (self.left_in_game, self.right_in_game);
        self.left_in_ui = false;
        self.left_in_game = false;
        self.right_in_ui = false;
        self.right_in_game = false;
        game
    }
}

/// Frames a save or load message stays on screen.
const STATUS_FRAMES: u32 = 150;

/// The scale in halves at which `base` becomes `res`, or 0 when it is none of the menu's.
fn halves_of(base: Resolution, res: Resolution) -> u32 {
    crate::settings::SCALES
        .into_iter()
        .find(|&h| crate::settings::scaled(base, h) == res)
        .unwrap_or(0)
}

/// The window and everything that draws into it, created once the event loop is running.
struct View {
    // Field order is drop order: the surface goes before the window it draws to.
    surface: wgpu::Surface<'static>,
    config: wgpu::SurfaceConfiguration,
    // The format frames are drawn in: the surface's, or its sRGB form.
    view_format: wgpu::TextureFormat,
    renderer: Renderer,
    gpu: Gpu,
    window: Arc<Window>,
    last: Instant,
    /// When the window opened, for the loading time.
    opened: Instant,
}

#[expect(
    clippy::disallowed_methods,
    reason = "the windowed loop paces the simulation by real time; nothing simulated reads it"
)]
fn now() -> Instant {
    Instant::now()
}

impl<G: Game> App<'_, G> {
    fn fail(&mut self, event_loop: &ActiveEventLoop, e: anyhow::Error) {
        self.error.get_or_insert(e);
        event_loop.exit();
    }

    fn open(&self, event_loop: &ActiveEventLoop) -> anyhow::Result<View> {
        let res = self.options.res;
        // Start at the largest whole scale that fits a 1080p screen; the window manager may resize it.
        let scale = (1920 / res.width).min(1080 / res.height).clamp(1, 4);
        let attributes = Window::default_attributes()
            .with_title(self.client.name)
            .with_inner_size(PhysicalSize::new(res.width * scale, res.height * scale));
        let window = Arc::new(
            event_loop
                .create_window(attributes)
                .context("create window")?,
        );
        let instance = Gpu::instance();
        let surface = instance
            .create_surface(Arc::clone(&window))
            .context("create surface")?;
        let gpu = Gpu::open_tier(
            instance,
            self.options.adapter,
            Some(&surface),
            self.options.tier,
        )
        .context("open GPU")?;
        log::info!("adapter: {}", gpu.describe());
        let caps = surface.get_capabilities(&gpu.adapter);
        // The canvas is sRGB. Drawing through an sRGB view shows its colours unchanged,
        // whether the surface format is sRGB itself or only allows an sRGB view.
        let format = caps
            .formats
            .iter()
            .copied()
            .find(wgpu::TextureFormat::is_srgb)
            .or_else(|| caps.formats.first().copied())
            .ok_or_else(|| anyhow!("the surface supports no formats on this adapter"))?;
        let view_format = format.add_srgb_suffix();
        let mut config = wgpu::SurfaceConfiguration {
            usage: wgpu::TextureUsages::RENDER_ATTACHMENT,
            format,
            color_space: wgpu::SurfaceColorSpace::Auto,
            width: 1,
            height: 1,
            desired_maximum_frame_latency: 2,
            present_mode: wgpu::PresentMode::Fifo,
            alpha_mode: wgpu::CompositeAlphaMode::Auto,
            view_formats: if view_format == format {
                Vec::new()
            } else {
                vec![view_format]
            },
        };
        let size = fit(window.inner_size(), &gpu).unwrap_or(PhysicalSize::new(1, 1));
        config.width = size.width;
        config.height = size.height;
        surface.configure(&gpu.device, &config);
        let render = RenderConfig {
            width: res.width,
            height: res.height,
            profile: self.profile.is_some(),
            look: self.client.look,
            water_debug: self.options.water_debug,
            ..RenderConfig::default()
        };
        let renderer =
            Renderer::new(&gpu, render, &(self.client.assets)()).context("create renderer")?;
        let view = View {
            surface,
            config,
            view_format,
            renderer,
            gpu,
            window,
            last: now(),
            opened: now(),
        };
        view.window.request_redraw();
        Ok(view)
    }

    fn say(&mut self, message: String) {
        log::info!("{message}");
        self.status = Some((message, STATUS_FRAMES));
    }

    /// The current tick as save text, with the last frame's render state.
    fn save_text(&self) -> anyhow::Result<String> {
        let render = match &self.view {
            Some(view) => Some(view.renderer.state().to_ron()?),
            None => None,
        };
        self.boot
            .session()
            .ok_or_else(|| anyhow!("the game hasn't started"))?
            .save(render.as_deref(), Some(&saves::meta_now()))
    }

    /// The session's tick; 0 before it starts.
    fn ticks(&self) -> u64 {
        self.boot.session().map_or(0, |s| s.ticks())
    }

    /// Sets up saves and autosave in live play, once the session exists.
    fn start_saves(&mut self) {
        if !self.options.live || self.saves.is_some() || self.boot.session().is_none() {
            return;
        }
        let Some(kind) = G::SAVES else { return };
        match saves::save_dir(self.client.name)
            .and_then(|dir| SaveManager::for_game(dir, kind.game))
        {
            Ok(manager) => {
                self.autosave = Autosave::new(self.client.autosave_minutes, self.ticks());
                self.saves = Some(manager);
            }
            Err(e) => log::warn!("saving is off: {e:#}"),
        }
    }

    /// Saves into slot `name`; autosaves are written on a thread, so the
    /// frame doesn't wait on the disk.
    fn save(&mut self, name: &str, background: bool) {
        self.finish_write();
        let Some(manager) = &self.saves else {
            return;
        };
        let path = manager.path(name);
        let result = path.and_then(|path| Ok((path, self.save_text()?)));
        let result = result.and_then(|(path, text)| {
            if background {
                self.writing = Some(
                    std::thread::Builder::new()
                        .name("autosave".into())
                        .spawn(move || saves::write_file(&path, &text).map(|()| path))
                        .context("start autosave writer")?,
                );
                Ok(None)
            } else {
                saves::write_file(&path, &text).map(|()| Some(path))
            }
        });
        let tick = self.ticks();
        match result {
            Ok(Some(path)) => self.say(format!("saved tick {tick} to {}", path.display())),
            Ok(None) => self.say(format!("autosaving tick {tick} to {name}")),
            Err(e) => self.say(format!("save failed: {e:#}")),
        }
    }

    /// Waits for a background save, reporting how it went.
    fn finish_write(&mut self) {
        if let Some(handle) = self.writing.take() {
            match handle
                .join()
                .unwrap_or_else(|_| Err(anyhow!("autosave thread panicked")))
            {
                Ok(path) => log::info!("autosaved to {}", path.display()),
                Err(e) => {
                    let message = format!("autosave failed: {e:#}");
                    log::error!("{message}");
                    self.status = Some((message, STATUS_FRAMES));
                }
            }
        }
    }

    /// Loads slot `name` into the running session, then resumes the
    /// renderer from the save's render state.
    fn load(&mut self, name: &str) {
        self.finish_write();
        let Some(manager) = &self.saves else {
            return;
        };
        let text = manager.read(name);
        self.release_cursor_mouse();
        let result = text
            .and_then(|text| match self.boot.session_mut() {
                Some(session) => session.load(&text),
                None => Err(anyhow!("the game hasn't started")),
            })
            .with_context(|| format!("load {name}"));
        match result {
            Ok(render) => {
                let tick = self.ticks();
                if let Some(a) = &mut self.autosave {
                    a.restart(tick);
                }
                if let Some(view) = &mut self.view {
                    // The time spent loading isn't play time.
                    view.last = now();
                    match render.as_deref().map(RenderState::from_ron).transpose() {
                        Ok(Some(Some(state))) => view.renderer.resume(&state),
                        Ok(Some(None)) => {
                            log::warn!("{name}: render state of another version; drawing afresh");
                        }
                        Ok(None) => {}
                        Err(e) => log::warn!("{name}: {e:#}; drawing afresh"),
                    }
                }
                self.say(format!("loaded {name} at tick {tick}"));
            }
            Err(e) => self.say(format!("{e:#}")),
        }
    }

    fn open_menu(&mut self, event_loop: &ActiveEventLoop) {
        self.finish_write();
        let Some(manager) = &self.saves else {
            return;
        };
        let entries = manager.list().unwrap_or_else(|e| {
            log::error!("{e:#}");
            Vec::new()
        });
        self.menu = Some(SaveMenu::new(entries));
        self.release_cursor_mouse();
        self.ui.set_interactive(true);
        let route = self.router.set_ui_focus(true);
        self.route(event_loop, route);
        if let Some(session) = self.boot.session_mut() {
            session.release_all();
        }
    }

    fn close_menu(&mut self, event_loop: &ActiveEventLoop) {
        self.menu = None;
        if let Some(view) = &mut self.view {
            view.last = now();
        }
        // Opened from the pause menu: back to it, still holding the pointer free.
        if self.pause.is_some() {
            return;
        }
        self.ui.set_interactive(self.router.cursor());
        let route = self.router.set_ui_focus(false);
        self.route(event_loop, route);
    }

    /// Ctrl toggles cursor mode in live play once the game runs, outside the
    /// menus, unless the game binds Ctrl itself.
    fn cursor_key(&self, code: crate::KeyCode) -> bool {
        use crate::KeyCode;
        self.options.live
            && matches!(code, KeyCode::ControlLeft | KeyCode::ControlRight)
            && self.boot.session().is_some()
            && self.pause.is_none()
            && self.menu.is_none()
            && !self
                .client
                .bindings
                .iter()
                .any(|(inp, _)| *inp == crate::Input::Key(code))
    }

    /// F5 quick-saves, F9 quick-loads and F6 opens or closes the save menu,
    /// in live play, unless the game binds the key itself.
    fn save_key(&mut self, event_loop: &ActiveEventLoop, code: crate::KeyCode) -> bool {
        use crate::KeyCode;
        if self.saves.is_none()
            || !matches!(code, KeyCode::F5 | KeyCode::F6 | KeyCode::F9)
            || self
                .client
                .bindings
                .iter()
                .any(|(inp, _)| *inp == crate::Input::Key(code))
        {
            return false;
        }
        match code {
            KeyCode::F5 => self.save(QUICKSAVE, false),
            KeyCode::F9 => {
                if self.menu.is_some() {
                    self.close_menu(event_loop);
                }
                if self.pause.is_some() {
                    self.close_pause(event_loop);
                }
                self.load(QUICKSAVE);
            }
            _ if self.menu.is_some() => self.close_menu(event_loop),
            _ => self.open_menu(event_loop),
        }
        true
    }

    /// Carries out the save menu's choice.
    fn menu_action(&mut self, event_loop: &ActiveEventLoop, action: MenuAction) {
        match action {
            MenuAction::None => {}
            MenuAction::Load(name) => {
                self.close_menu(event_loop);
                if self.pause.is_some() {
                    self.close_pause(event_loop);
                }
                self.load(&name);
            }
            MenuAction::Delete(name) => {
                if let Some(manager) = &self.saves {
                    match manager.delete(&name) {
                        Ok(()) => self.say(format!("deleted {name}")),
                        Err(e) => self.say(format!("{e:#}")),
                    }
                }
                self.open_menu(event_loop);
            }
            MenuAction::Save => {
                self.save(QUICKSAVE, false);
                self.open_menu(event_loop);
            }
            MenuAction::Close => self.close_menu(event_loop),
        }
    }

    fn open_pause(&mut self, event_loop: &ActiveEventLoop) {
        let places = self.boot.session().map(Session::places).unwrap_or_default();
        let choices = self
            .boot
            .session()
            .map(Session::choices)
            .unwrap_or_default();
        self.pause = Some(PauseMenu::new(
            places,
            choices,
            self.halves,
            self.saves.is_some(),
        ));
        self.release_cursor_mouse();
        self.ui.set_interactive(true);
        let route = self.router.set_ui_focus(true);
        self.route(event_loop, route);
        if let Some(session) = self.boot.session_mut() {
            session.release_all();
        }
    }

    fn release_cursor_mouse(&mut self) {
        let (left_game, right_game) = self.cursor_mouse.clear_all();
        self.ui.cancel_drag();
        if let Some(session) = self.boot.session_mut() {
            if left_game {
                session.input(crate::Input::Mouse(crate::MouseButton::Left), false);
            }
            if right_game {
                session.input(crate::Input::Mouse(crate::MouseButton::Right), false);
            }
        }
    }

    fn close_pause(&mut self, event_loop: &ActiveEventLoop) {
        self.pause = None;
        self.ui.set_interactive(self.router.cursor());
        let route = self.router.set_ui_focus(false);
        self.route(event_loop, route);
        if let Some(view) = &mut self.view {
            // The paused time isn't owed to the simulation.
            view.last = now();
        }
    }

    /// Carries out the pause menu's choice.
    fn pause_action(
        &mut self,
        event_loop: &ActiveEventLoop,
        action: PauseAction,
    ) -> anyhow::Result<()> {
        match action {
            PauseAction::None => {}
            PauseAction::Resume => self.close_pause(event_loop),
            PauseAction::GoTo(index) => {
                let name = self
                    .pause
                    .as_ref()
                    .and_then(|p| p.places.get(index).cloned())
                    .unwrap_or_default();
                let result = match self.boot.session_mut() {
                    Some(session) => session.go_to(index),
                    None => Err(anyhow!("the game hasn't started")),
                };
                self.close_pause(event_loop);
                match result {
                    Ok(()) => self.say(format!("went to {name}")),
                    Err(e) if self.boot.session().is_some_and(Session::finished) => {
                        return Err(e.context(format!("go to {name}")));
                    }
                    Err(e) => self.say(format!("go to {name}: {e:#}")),
                }
            }
            PauseAction::Choose(choice, option) => {
                let result = match self.boot.session_mut() {
                    Some(session) => session.choose(choice, option),
                    None => Err(anyhow!("the game hasn't started")),
                };
                if let Err(e) = result {
                    if self.boot.session().is_some_and(Session::finished) {
                        return Err(e.context("apply game choice"));
                    }
                    self.say(format!("{e:#}"));
                }
                // Stay in the menu, showing what's in effect now.
                let choices = self
                    .boot
                    .session()
                    .map(Session::choices)
                    .unwrap_or_default();
                if let Some(pause) = &mut self.pause {
                    pause.choices = choices;
                }
            }
            PauseAction::Scale(halves) => {
                if let Err(e) = self.rescale(halves) {
                    self.say(format!("pixel scale: {e:#}"));
                }
                if let Some(pause) = &mut self.pause {
                    pause.halves = self.halves;
                }
            }
            PauseAction::Saves => {
                self.open_menu(event_loop);
            }
            PauseAction::Quit => event_loop.exit(),
        }
        Ok(())
    }

    /// Redraws at `halves` of the game's 1x canvas: a new renderer at the new
    /// size, given the terrain and resumed from the old one's state, and the
    /// choice written to the settings file.
    fn rescale(&mut self, halves: u32) -> anyhow::Result<()> {
        if halves != self.halves {
            self.rebuild(halves)?;
        }
        if let Some(path) = &self.options.settings {
            let settings = crate::settings::Settings {
                scale_halves: Some(halves),
            };
            settings
                .write(path)
                .with_context(|| format!("save settings to {}", path.display()))?;
        }
        Ok(())
    }

    /// Replaces the renderer with one drawing `halves` of the game's 1x canvas.
    fn rebuild(&mut self, halves: u32) -> anyhow::Result<()> {
        let Some(view) = &mut self.view else {
            return Ok(());
        };
        let res = crate::settings::scaled(self.client.canvas, halves);
        let config = RenderConfig {
            width: res.width,
            height: res.height,
            ..view.renderer.config()
        };
        let state = view.renderer.state();
        let mut renderer =
            Renderer::new(&view.gpu, config, &(self.client.assets)()).context("create renderer")?;
        renderer
            .set_terrain(&view.gpu, self.terrain.clone())
            .context("draw the terrain")?;
        renderer.resume(&state);
        view.renderer = renderer;
        view.last = now();
        self.halves = halves;
        self.say(format!("pixel scale {}x{}", res.width, res.height));
        Ok(())
    }

    /// Carries out a route.
    fn route(&mut self, event_loop: &ActiveEventLoop, route: Route) {
        match route {
            Route::Game(input, down) => {
                if let Some(session) = self.boot.session_mut() {
                    session.input(input, down);
                }
            }
            Route::Ui(event) => {
                self.ui.on_event(&event);
                if self.ui.take_escape() {
                    // Escape steps back: from the save menu to the pause menu, if one is open.
                    if self.menu.is_some() {
                        self.close_menu(event_loop);
                        return;
                    }
                    if self.pause.is_some() {
                        self.close_pause(event_loop);
                        return;
                    }
                    let grab_route = self.router.set_ui_focus(false);
                    self.ui.set_interactive(self.router.cursor());
                    self.route(event_loop, grab_route);
                }
            }
            Route::Grab => {
                if let Some(view) = &self.view {
                    self.router.grabbed(view.grab(true));
                }
            }
            Route::Release => {
                if let Some(view) = &self.view {
                    view.grab(false);
                }
                self.router.grabbed(false);
                if let Some(session) = self.boot.session_mut() {
                    session.release_all();
                }
            }
            Route::Menu => self.open_pause(event_loop),
            Route::Free => {
                if let Some(view) = &self.view {
                    view.grab(false);
                }
                self.router.grabbed(false);
            }
            Route::Look(down) => {
                if let Some(view) = &self.view {
                    self.router.grabbed(down && view.grab(down));
                    if !down {
                        view.grab(false);
                    }
                }
            }
            Route::Quit => event_loop.exit(),
            Route::Ignore => {}
        }
    }

    fn redraw(&mut self) -> anyhow::Result<(bool, MenuAction, PauseAction)> {
        let Some(view) = &mut self.view else {
            return Ok((true, MenuAction::None, PauseAction::None));
        };
        match self.boot.poll()? {
            Poll::Waiting => {
                view.loading(&mut self.ui)?;
                return Ok((true, MenuAction::None, PauseAction::None));
            }
            Poll::Started(terrain) => {
                self.terrain = Some(terrain.clone());
                view.renderer
                    .set_terrain(&view.gpu, Some(terrain))
                    .context("draw the terrain")?;
                log::info!(
                    "terrain ready after {} loading frames, {:.2} s",
                    self.boot.waited,
                    view.opened.elapsed().as_secs_f64()
                );
                // The wait is no time the game should catch up on.
                view.last = now();
            }
            Poll::Running => {}
        }
        let session = self
            .boot
            .session_mut()
            .expect("the session runs once the terrain is ready");
        let t = now();
        let elapsed = t.duration_since(view.last);
        view.last = t;
        self.fps_counter.update(elapsed);
        // Escape opens the pause menu once the game runs, in live play.
        self.router.set_menu(self.options.live);
        // Game screens open cursor mode on the rising edge when they appear and
        // release it on the falling edge when all close, leaving `Ctrl` free to
        // toggle the cursor on or off while screens remain open.
        let wants = self.options.live && {
            let runner = session.runner();
            runner.game.wants_cursor(&runner.sim)
        };
        let route = if wants && !self.prev_wants_cursor {
            if !self.router.cursor() {
                self.screen_cursor = true;
                self.ui.set_interactive(true);
                self.router.set_cursor(true)
            } else {
                Route::Ignore
            }
        } else if !wants && self.prev_wants_cursor && self.screen_cursor {
            self.screen_cursor = false;
            let route = self.router.set_cursor(false);
            self.ui.set_interactive(self.router.is_ui_focused());
            route
        } else {
            Route::Ignore
        };
        self.prev_wants_cursor = wants;
        match route {
            Route::Free => {
                view.grab(false);
                self.router.grabbed(false);
            }
            Route::Grab => self.router.grabbed(view.grab(true)),
            _ => {}
        }
        let before = session.ticks();
        // The pause menu stops the clock: nothing ticks and the time isn't owed later.
        let alpha = if self.pause.is_some() || self.menu.is_some() {
            1.0
        } else {
            session.advance(elapsed)?
        };
        let ticked = now();
        let runner = session.runner();
        let info = view
            .renderer
            .render(&view.gpu, runner.prev(), runner.curr(), alpha);
        let rendered = now();

        let screen_size = (view.config.width, view.config.height);
        let scale = UiContext::recommend_scale(screen_size.1);
        self.ui.begin_frame(screen_size, scale);

        let font = view.renderer.ui_font();
        let icons = view.renderer.ui_icons();
        let mut ui_list = UiDrawList::with_white_uv(font.white_uv());
        let ui_state = UiState {
            snapshot: runner.curr(),
            world: &runner.sim.world,
            font,
            icons,
            fps: self.fps_counter.fps,
            frame_time_ms: self.fps_counter.last_frame_ms,
            measured: true,
            screen_size,
        };

        // The save or pause menu takes the game's UI's place while it is open.
        let mut action = MenuAction::None;
        let mut paused = PauseAction::None;
        match (&mut self.menu, &mut self.pause) {
            (Some(menu), _) => action = menu.draw(&mut self.ui, &mut ui_list, font),
            (None, Some(pause)) => paused = pause.draw(&mut self.ui, &mut ui_list, font),
            (None, None) => {
                if let Some(ui_fn) = self.client.ui {
                    ui_fn(&ui_state, &mut self.ui, &mut ui_list);
                }
            }
        }
        if let Some((message, frames)) = &mut self.status {
            let s = self.ui.scale() as f32;
            let y = screen_size.1 as f32 - (font.line_height + 8.0) * s;
            self.ui.label(
                &mut ui_list,
                font,
                [8.0 * s, y],
                message,
                [1.0, 0.95, 0.7, 1.0],
            );
            *frames -= 1;
            if *frames == 0 {
                self.status = None;
            }
        }
        self.ui.end_frame();
        for command in self.ui.take_commands() {
            session.command(command);
        }

        if !self.ui.is_interactive() && self.router.is_ui_focused() {
            self.router.set_ui_focus(false);
            if self.options.live && !self.router.cursor() {
                self.router.grabbed(view.grab(true));
            }
        }

        view.renderer.set_ui(Some(ui_list));

        let present = view.present()?;
        if let Some(p) = &mut self.profile {
            // A frame's ticks are timed together; each gets the average.
            let ran = session.ticks() - before;
            if ran > 0 {
                let per = (ticked - t) / u32::try_from(ran).unwrap_or(u32::MAX);
                for _ in 0..ran {
                    p.tick(per);
                }
            }
            p.frame(&info);
            p.present_opt(present);
            p.cpu_frame(rendered - t);
        }
        Ok((!session.finished(), action, paused))
    }
}

/// What the loading frame says while the terrain is built.
const LOADING: &str = "Generating the world...";

/// `size`, shrunk to what the device can render to; `None` while it's zero (minimized).
fn fit(size: PhysicalSize<u32>, gpu: &Gpu) -> Option<PhysicalSize<u32>> {
    if size.width == 0 || size.height == 0 {
        return None;
    }
    let max = gpu.device.limits().max_texture_dimension_2d;
    Some(PhysicalSize::new(size.width.min(max), size.height.min(max)))
}

impl View {
    /// Captures or releases the pointer, and says whether it's captured now.
    /// Locked where the platform can (Wayland), confined where it can't (X11);
    /// raw motion arrives either way.
    fn grab(&self, on: bool) -> bool {
        let result = if on {
            self.window
                .set_cursor_grab(CursorGrabMode::Locked)
                .or_else(|_| self.window.set_cursor_grab(CursorGrabMode::Confined))
        } else {
            self.window.set_cursor_grab(CursorGrabMode::None)
        };
        let captured = match result {
            Ok(()) => on,
            Err(e) => {
                log::warn!("pointer grab: {e}");
                false
            }
        };
        self.window.set_cursor_visible(!captured);
        captured
    }

    /// Draws and presents a loading frame: an empty world under the
    /// [`LOADING`] line.
    fn loading(&mut self, ui: &mut UiContext) -> anyhow::Result<()> {
        let empty = Snapshot::default();
        self.renderer.render(&self.gpu, &empty, &empty, 1.0);
        let screen = (self.config.width, self.config.height);
        let scale = UiContext::recommend_scale(screen.1);
        ui.begin_frame(screen, scale);
        let font = self.renderer.ui_font();
        let mut list = UiDrawList::with_white_uv(font.white_uv());
        let s = scale as f32;
        ui.label(
            &mut list,
            font,
            [16.0 * s, screen.1 as f32 - 32.0 * s],
            LOADING,
            [0.9, 0.9, 0.9, 1.0],
        );
        ui.end_frame();
        self.renderer.set_ui(Some(list));
        self.present()?;
        Ok(())
    }

    fn resize(&mut self, size: PhysicalSize<u32>) {
        let Some(size) = fit(size, &self.gpu) else {
            return;
        };
        self.config.width = size.width;
        self.config.height = size.height;
        self.surface.configure(&self.gpu.device, &self.config);
    }

    /// Presents the canvas; returns the present pass's GPU time when profiling.
    fn present(&mut self) -> anyhow::Result<Option<Duration>> {
        let frame = match self.surface.get_current_texture() {
            wgpu::CurrentSurfaceTexture::Success(frame)
            | wgpu::CurrentSurfaceTexture::Suboptimal(frame) => frame,
            wgpu::CurrentSurfaceTexture::Timeout | wgpu::CurrentSurfaceTexture::Occluded => {
                return Ok(None);
            }
            wgpu::CurrentSurfaceTexture::Outdated => {
                self.surface.configure(&self.gpu.device, &self.config);
                return Ok(None);
            }
            wgpu::CurrentSurfaceTexture::Lost => {
                self.surface = self
                    .gpu
                    .instance
                    .create_surface(Arc::clone(&self.window))
                    .context("recreate lost surface")?;
                self.surface.configure(&self.gpu.device, &self.config);
                return Ok(None);
            }
            wgpu::CurrentSurfaceTexture::Validation => {
                return Err(anyhow!("surface validation error"));
            }
        };
        let target = frame.texture.create_view(&wgpu::TextureViewDescriptor {
            format: Some(self.view_format),
            ..Default::default()
        });
        let gpu_time = self.renderer.present(
            &self.gpu,
            &target,
            self.view_format,
            (self.config.width, self.config.height),
            false,
        );
        self.window.pre_present_notify();
        self.gpu.queue.present(frame);
        Ok(gpu_time)
    }
}

impl<G: Game> ApplicationHandler for App<'_, G> {
    fn resumed(&mut self, event_loop: &ActiveEventLoop) {
        if self.view.is_some() || self.error.is_some() {
            return;
        }
        match self.open(event_loop) {
            Ok(view) => {
                self.view = Some(view);
                if self.router.wants_grab() {
                    // On X11 this usually fails until the window is viewable; focus retries it.
                    self.route(event_loop, Route::Grab);
                }
            }
            Err(e) => self.fail(event_loop, e),
        }
    }

    fn window_event(&mut self, event_loop: &ActiveEventLoop, _: WindowId, event: WindowEvent) {
        if self.error.is_some() || !self.focus.accepts(&event) {
            return;
        }
        let route = match event {
            WindowEvent::CloseRequested => Route::Quit,
            WindowEvent::Resized(size) => {
                if let Some(view) = &mut self.view {
                    view.resize(size);
                }
                Route::Ignore
            }
            WindowEvent::Focused(focused) => {
                if !focused {
                    self.ui.set_shift(false);
                    self.release_cursor_mouse();
                }
                self.router.focus(focused)
            }
            WindowEvent::CursorMoved { position, .. } => {
                self.ui.on_cursor(position.x as f32, position.y as f32);
                Route::Ignore
            }
            WindowEvent::ModifiersChanged(modifiers) => {
                self.ui.set_shift(modifiers.state().shift_key());
                Route::Ignore
            }
            WindowEvent::CursorLeft { .. } => {
                self.ui.on_cursor_left();
                Route::Ignore
            }
            WindowEvent::MouseWheel { delta, .. } => {
                let notches = match delta {
                    winit::event::MouseScrollDelta::LineDelta(_, y) => y,
                    winit::event::MouseScrollDelta::PixelDelta(pos) => (pos.y / 20.0) as f32,
                };
                if self.router.is_grabbed() {
                    // In play the wheel is game input: each notch a press of its binding.
                    if notches != 0.0
                        && let Some(session) = self.boot.session_mut()
                    {
                        let count = notches.abs().round().clamp(1.0, 16.0) as u32;
                        session.wheel(notches > 0.0, count);
                    }
                } else {
                    self.ui.on_scroll(notches);
                }
                Route::Ignore
            }
            WindowEvent::KeyboardInput {
                event,
                is_synthetic,
                ..
            } => match event.physical_key {
                PhysicalKey::Code(code)
                    if event.state == ElementState::Pressed
                        && !is_synthetic
                        && !event.repeat
                        && self.save_key(event_loop, code) =>
                {
                    Route::Ignore
                }
                PhysicalKey::Code(code)
                    if event.state == ElementState::Pressed
                        && !is_synthetic
                        && !event.repeat
                        && self.cursor_key(code) =>
                {
                    let on = !self.router.cursor();
                    self.screen_cursor = on && self.prev_wants_cursor;
                    let route = self.router.set_cursor(on);
                    self.ui.set_interactive(on || self.router.is_ui_focused());
                    route
                }
                PhysicalKey::Code(code) => {
                    if !self.router.is_ui_focused()
                        && event.state == ElementState::Pressed
                        && !is_synthetic
                        && !event.repeat
                        && code == crate::KeyCode::Tab
                        && !self
                            .client
                            .bindings
                            .iter()
                            .any(|(inp, _)| *inp == crate::Input::Key(crate::KeyCode::Tab))
                    {
                        let route = self.router.set_ui_focus(true);
                        self.ui.set_interactive(true);
                        route
                    } else {
                        self.router.key(
                            code,
                            event.state == ElementState::Pressed,
                            event.repeat,
                            is_synthetic,
                            self.boot.session().is_some_and(|session| {
                                let runner = session.runner();
                                runner.game.wants_escape(&runner.sim)
                            }),
                        )
                    }
                }
                PhysicalKey::Unidentified(_) => Route::Ignore,
            },
            WindowEvent::MouseInput { state, button, .. } => {
                let down = state == ElementState::Pressed;
                self.cursor_mouse.route(
                    &mut self.router,
                    button,
                    down,
                    self.ui.pointer_over_ui(),
                    self.ui.is_dragging(),
                )
            }
            WindowEvent::RedrawRequested => {
                let starting = self.boot.session().is_none();
                match self.redraw() {
                    Ok((true, action, paused)) => {
                        if starting {
                            self.start_saves();
                        }
                        if self
                            .writing
                            .as_ref()
                            .is_some_and(std::thread::JoinHandle::is_finished)
                        {
                            self.finish_write();
                        }
                        self.menu_action(event_loop, action);
                        if let Err(e) = self.pause_action(event_loop, paused) {
                            return self.fail(event_loop, e);
                        }
                        let tick = self.ticks();
                        if let (Some(a), Some(manager)) = (&mut self.autosave, &self.saves)
                            && self.menu.is_none()
                            && self.pause.is_none()
                            && self.writing.is_none()
                        {
                            match a.due_for(tick, manager) {
                                Ok(Some(slot)) => self.save(&slot, true),
                                Ok(None) => {}
                                Err(e) => self.say(format!("autosave failed: {e:#}")),
                            }
                        }
                        if let Some(view) = &self.view {
                            view.window.request_redraw();
                        }
                    }
                    Ok((false, _, _)) => event_loop.exit(),
                    Err(e) => self.fail(event_loop, e),
                }
                Route::Ignore
            }
            _ => Route::Ignore,
        };
        self.route(event_loop, route);
    }

    fn device_event(&mut self, _: &ActiveEventLoop, _: DeviceId, event: DeviceEvent) {
        if let DeviceEvent::MouseMotion { delta } = event
            && self.router.is_grabbed()
            && let Some(session) = self.boot.session_mut()
        {
            session.motion(delta.0, delta.1);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{Input, MouseButton, UiEvent};

    #[test]
    fn cursor_mode_left_click_routes_to_ui_over_panels_and_game_outside() {
        let mut router = Router::new(true);
        router.set_cursor(true);
        let mut mouse = CursorMouseState::default();

        // Click over UI window, drag outside, release outside -> both go to UI.
        assert_eq!(
            mouse.route(&mut router, MouseButton::Left, true, true, false),
            Route::Ui(UiEvent::Primary(true))
        );
        assert_eq!(
            mouse.route(&mut router, MouseButton::Left, false, false, true),
            Route::Ui(UiEvent::Primary(false))
        );

        // Click outside UI window -> goes to game, even if cursor mode toggles off before release.
        assert_eq!(
            mouse.route(&mut router, MouseButton::Left, true, false, false),
            Route::Game(Input::Mouse(MouseButton::Left), true)
        );
        router.set_cursor(false);
        assert_eq!(
            mouse.route(&mut router, MouseButton::Left, false, true, false),
            Route::Game(Input::Mouse(MouseButton::Left), false)
        );
    }

    #[test]
    fn grabbed_mouse_press_still_releases_to_game_after_entering_cursor_mode() {
        let mut router = Router::new(true);
        router.grabbed(true);
        let mut mouse = CursorMouseState::default();

        // Hold LMB and RMB while grabbed, then open cursor mode before releasing.
        assert_eq!(
            mouse.route(&mut router, MouseButton::Left, true, false, false),
            Route::Game(Input::Mouse(MouseButton::Left), true)
        );
        assert_eq!(
            mouse.route(&mut router, MouseButton::Right, true, false, false),
            Route::Game(Input::Mouse(MouseButton::Right), true)
        );
        router.set_cursor(true);
        router.grabbed(false);
        assert_eq!(
            mouse.route(&mut router, MouseButton::Left, false, true, false),
            Route::Game(Input::Mouse(MouseButton::Left), false)
        );
        assert_eq!(
            mouse.route(&mut router, MouseButton::Right, false, true, false),
            Route::Game(Input::Mouse(MouseButton::Right), false)
        );
    }
}
