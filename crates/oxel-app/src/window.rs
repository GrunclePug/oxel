//! `play` and `replay`: the window, the surface and the pointer (SPEC 5.10).
//!
//! Everything that decides what the game sees lives in [`Session`]; this module
//! only turns winit events into session calls and presents frames.

use std::path::Path;
use std::sync::Arc;
use std::time::{Duration, Instant};

use anyhow::{Context, anyhow};
use oxel_core::{Game, Snapshot};
use oxel_render::{AdapterChoice, Gpu, RenderConfig, Renderer, UiDrawList};
use winit::application::ApplicationHandler;
use winit::dpi::PhysicalSize;
use winit::event::{DeviceEvent, DeviceId, ElementState, WindowEvent};
use winit::event_loop::{ActiveEventLoop, ControlFlow, EventLoop};
use winit::keyboard::PhysicalKey;
use winit::window::{CursorGrabMode, Window, WindowId};

use crate::Client;
use crate::boot::{Boot, Poll, Start};
use crate::cli::Resolution;
use crate::profile::Profile;
use crate::router::{Route, Router};
use crate::session::Session;
use crate::terrain::TerrainEnv;
use crate::ui::{UiContext, UiState};

/// How a windowed run is set up.
pub(crate) struct Options<'a> {
    pub res: Resolution,
    pub adapter: &'a AdapterChoice,
    /// Whether input is live (the pointer is captured) or replayed.
    pub live: bool,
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
    let mut app = App {
        client,
        options,
        boot,
        router: Router::new(options.live),
        ui: UiContext::new(),
        profile,
        view: None,
        error: None,
        fps_counter: FpsCounter::new(),
    };
    let result = event_loop.run_app(&mut app).context("run event loop");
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
    router: Router,
    ui: UiContext,
    profile: Option<&'a mut Profile>,
    view: Option<View>,
    error: Option<anyhow::Error>,
    fps_counter: FpsCounter,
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
        let gpu = Gpu::open(instance, self.options.adapter, Some(&surface)).context("open GPU")?;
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
                    let grab_route = self.router.set_ui_focus(false);
                    self.ui.set_interactive(false);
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
            Route::Quit => event_loop.exit(),
            Route::Ignore => {}
        }
    }

    fn redraw(&mut self) -> anyhow::Result<bool> {
        let Some(view) = &mut self.view else {
            return Ok(true);
        };
        match self.boot.poll()? {
            Poll::Waiting => {
                view.loading(&mut self.ui)?;
                return Ok(true);
            }
            Poll::Started(terrain) => {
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
        let before = session.ticks();
        let alpha = session.advance(elapsed)?;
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
        let mut ui_list = UiDrawList::with_white_uv(font.white_uv());
        let ui_state = UiState {
            snapshot: runner.curr(),
            world: &runner.sim.world,
            font,
            fps: self.fps_counter.fps,
            frame_time_ms: self.fps_counter.last_frame_ms,
            measured: true,
            screen_size,
        };

        if let Some(ui_fn) = self.client.ui {
            ui_fn(&ui_state, &mut self.ui, &mut ui_list);
        }
        self.ui.end_frame();

        if !self.ui.is_interactive() && self.router.is_ui_focused() {
            self.router.set_ui_focus(false);
            if self.options.live {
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
        Ok(!session.finished())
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
        if self.error.is_some() {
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
            WindowEvent::Focused(focused) => self.router.focus(focused),
            WindowEvent::CursorMoved { position, .. } => {
                self.ui.on_cursor(position.x as f32, position.y as f32);
                Route::Ignore
            }
            WindowEvent::CursorLeft { .. } => {
                self.ui.on_cursor_left();
                Route::Ignore
            }
            WindowEvent::MouseWheel { delta, .. } => {
                match delta {
                    winit::event::MouseScrollDelta::LineDelta(_, y) => self.ui.on_scroll(y),
                    winit::event::MouseScrollDelta::PixelDelta(pos) => {
                        self.ui.on_scroll((pos.y / 20.0) as f32)
                    }
                }
                Route::Ignore
            }
            WindowEvent::KeyboardInput {
                event,
                is_synthetic,
                ..
            } => match event.physical_key {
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
                        )
                    }
                }
                PhysicalKey::Unidentified(_) => Route::Ignore,
            },
            WindowEvent::MouseInput { state, button, .. } => {
                self.router.button(button, state == ElementState::Pressed)
            }
            WindowEvent::RedrawRequested => {
                match self.redraw() {
                    Ok(true) => {
                        if let Some(view) = &self.view {
                            view.window.request_redraw();
                        }
                    }
                    Ok(false) => event_loop.exit(),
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

/// Writes `text` to `path` through a temporary file, so a crash never leaves half a file.
pub(crate) fn write_atomic(path: &Path, text: &str) -> anyhow::Result<()> {
    let name = path
        .file_name()
        .ok_or_else(|| anyhow!("{} has no file name", path.display()))?;
    let mut tmp_name = name.to_os_string();
    tmp_name.push(".tmp");
    let tmp = path.with_file_name(tmp_name);
    std::fs::write(&tmp, text).with_context(|| format!("write {}", tmp.display()))?;
    std::fs::rename(&tmp, path).with_context(|| format!("rename to {}", path.display()))
}
