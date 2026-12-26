//! Native desktop event loop. The world steps on its own thread, and each
//! frame draws the moment between two ticks that is due now.
use crate::{
    display::Display,
    field::{Command, Field},
    game::Game,
    options::Options,
    stage::{Picture, Stage},
};
use anyhow::{Context, Result, bail};
use oxel_ground::systems::{clock::Live, cores};
use oxel_ground_render::Gpu;
use std::{
    fs::File,
    io::Write,
    sync::{Arc, mpsc::Sender},
    time::{Duration, Instant},
};
use wgpu::{CurrentSurfaceTexture as SurfaceFrame, Instance, Surface, SurfaceConfiguration};
use winit::{
    application::ApplicationHandler,
    dpi::LogicalSize,
    event::{ElementState, WindowEvent},
    event_loop::{ActiveEventLoop, ControlFlow, EventLoop},
    keyboard::{KeyCode, PhysicalKey},
    window::{Fullscreen, Window, WindowId},
};

pub fn run(options: Options) -> Result<()> {
    let event_loop = EventLoop::new()?;
    let mut app = Application {
        options,
        active: None,
        error: None,
    };
    event_loop.run_app(&mut app)?;
    if let Some(err) = app.error {
        return Err(err);
    }
    Ok(())
}

struct Application {
    options: Options,
    active: Option<Session>,
    error: Option<anyhow::Error>,
}
impl ApplicationHandler for Application {
    fn resumed(&mut self, events: &ActiveEventLoop) {
        if self.active.is_some() {
            return;
        }
        match Session::open(events, &self.options) {
            Ok(session) => {
                self.active = Some(session);
            }
            Err(e) => {
                self.error = Some(e);
                events.exit();
            }
        }
    }
    fn window_event(&mut self, events: &ActiveEventLoop, id: WindowId, event: WindowEvent) {
        let Some(s) = self.active.as_mut() else {
            return;
        };
        if s.window.id() != id {
            return;
        }
        let _ = s.input.on_window_event(&s.window, &event);
        match event {
            WindowEvent::CloseRequested => events.exit(),
            WindowEvent::Focused(false) => {
                s.game.desk.lose_focus();
                s.ctrl = false;
            }
            WindowEvent::ModifiersChanged(m) => s.ctrl = m.state().control_key(),
            WindowEvent::KeyboardInput { event, .. }
                if !event.repeat && event.state == ElementState::Pressed =>
            {
                match event.physical_key {
                    _ if s.ctrl
                        && event
                            .logical_key
                            .to_text()
                            .is_some_and(|k| k.eq_ignore_ascii_case("q")) =>
                    {
                        events.exit()
                    }
                    PhysicalKey::Code(KeyCode::F11) => {
                        let new = s
                            .window
                            .fullscreen()
                            .is_none()
                            .then_some(Fullscreen::Borderless(None));
                        s.window.set_fullscreen(new);
                    }
                    _ => {}
                }
            }
            WindowEvent::Resized(_) => {
                s.dirty = true;
                s.window.request_redraw();
            }
            WindowEvent::Occluded(hidden) => {
                s.hidden = hidden;
                s.last = Instant::now();
                if !hidden {
                    s.window.request_redraw();
                }
            }
            WindowEvent::RedrawRequested => {
                if let Err(e) = s.draw() {
                    self.error = Some(e);
                    events.exit();
                }
            }
            _ => {}
        }
    }
    fn about_to_wait(&mut self, events: &ActiveEventLoop) {
        let Some(s) = self.active.as_mut() else {
            return;
        };
        let size = s.window.inner_size();
        if s.hidden || size.width == 0 || size.height == 0 {
            events.set_control_flow(ControlFlow::Wait);
        } else if let Some(t) = s.retry
            && t > Instant::now()
        {
            events.set_control_flow(ControlFlow::WaitUntil(t));
        } else {
            events.set_control_flow(ControlFlow::Wait);
            s.window.request_redraw();
        }
    }
}

struct Session {
    instance: Instance,
    surface: Surface<'static>,
    window: Arc<Window>,
    config: SurfaceConfiguration,
    gpu: Gpu,
    stage: Stage,
    input: egui_winit::State,
    display: Display,
    game: Game,
    live: Live<Field>,
    orders: Sender<Vec<Command>>,
    last: Instant,
    rate_start: Instant,
    frames: u32,
    hidden: bool,
    dirty: bool,
    ctrl: bool,
    retry: Option<Instant>,
    log: Option<File>,
}
impl Session {
    fn open(events: &ActiveEventLoop, opts: &Options) -> Result<Self> {
        let window = Arc::new(
            events.create_window(
                Window::default_attributes()
                    .with_title("Oxel Lab")
                    .with_inner_size(LogicalSize::new(opts.width, opts.height))
                    .with_min_inner_size(LogicalSize::new(640, 400)),
            )?,
        );
        let size = window.inner_size();
        let instance = Instance::default();
        let surface = instance.create_surface(window.clone())?;
        let gpu = crate::memory::open(&instance, Some(&surface))?;
        let mut config = surface
            .get_default_config(&gpu.adapter, size.width.max(1), size.height.max(1))
            .context("no suitable window format")?;
        let caps = surface.get_capabilities(&gpu.adapter);
        if let Some(format) = caps.formats.into_iter().find(|f| {
            matches!(
                f,
                wgpu::TextureFormat::Bgra8Unorm | wgpu::TextureFormat::Rgba8Unorm
            )
        }) {
            config.format = format;
        }
        config.present_mode = wgpu::PresentMode::Fifo;
        config.desired_maximum_frame_latency = 2;
        surface.configure(&gpu.device, &config);
        let display = Display::new(&gpu, config.format);
        let input = egui_winit::State::new(
            display.ctx.clone(),
            egui::ViewportId::ROOT,
            &window,
            Some(window.scale_factor() as f32),
            None,
            Some(gpu.device.limits().max_texture_dimension_2d as usize),
        );
        let site = opts.site()?;
        let mut field = Field::new(opts.map, site, opts.seed, opts.craft);
        field.patient = false;
        field.measured = opts.session_log.is_some();
        let mut game = Game::new(opts, site, &mut field);
        game.desk.traces = gpu.rays;
        let stage = Stage::new(
            &gpu,
            [config.width, config.height],
            config.format,
            &game.desk,
        )?;
        let log = opts.session_log.as_ref().map(File::create).transpose()?;
        let live = Live::start(field, cores::near_the_cache);
        let now = Instant::now();
        window.request_redraw();
        Ok(Self {
            instance,
            surface,
            window,
            config,
            gpu,
            stage,
            input,
            display,
            game,
            orders: live.sender(),
            live,
            last: now,
            rate_start: now,
            frames: 0,
            hidden: false,
            dirty: false,
            ctrl: false,
            retry: None,
            log,
        })
    }

    fn draw(&mut self) -> Result<()> {
        let actual = self.window.inner_size();
        if self.hidden || actual.width == 0 || actual.height == 0 {
            self.last = Instant::now();
            return Ok(());
        }
        self.retry = None;
        let size = [actual.width, actual.height];
        if self.dirty || [self.config.width, self.config.height] != size {
            self.config.width = actual.width;
            self.config.height = actual.height;
            self.surface.configure(&self.gpu.device, &self.config);
            self.dirty = false;
        }
        let image = match self.surface.get_current_texture() {
            SurfaceFrame::Success(image) => image,
            SurfaceFrame::Suboptimal(image) => {
                self.dirty = true;
                image
            }
            SurfaceFrame::Outdated => {
                self.dirty = true;
                return Ok(());
            }
            SurfaceFrame::Lost => {
                self.surface = self.instance.create_surface(self.window.clone())?;
                self.dirty = true;
                return Ok(());
            }
            SurfaceFrame::Timeout | SurfaceFrame::Occluded => {
                self.last = Instant::now();
                self.retry = Some(self.last + Duration::from_millis(65));
                return Ok(());
            }
            SurfaceFrame::Validation => bail!("GPU rejected the window surface"),
        };
        let now = Instant::now();
        let elapsed = now.duration_since(self.last).as_secs_f64();
        self.last = now;
        let raw = self.input.take_egui_input(&self.window);
        let mut overlay = self.display.ui(raw, &mut self.game, Some(elapsed));
        self.input
            .handle_platform_output(&self.window, std::mem::take(&mut overlay.platform_output));
        let asked = Instant::now();
        self.live.set_speed(self.game.desk.speed());
        self.live.set_rate(self.game.desk.beat());
        let frame = self.live.frame();
        self.game.show(&frame, elapsed);
        // Beyond the mesh there is no ground to stand on or to point at.
        let shown = frame.picture;
        let height = |p| shown.mesh.height_at(p).unwrap_or(f64::NEG_INFINITY);
        // A simulation that ended reports why in the next frame.
        let _ = self.orders.send(self.game.commands(size, height));
        self.frames += 1;
        let window = now.duration_since(self.rate_start).as_secs_f32();
        if window >= 0.45 {
            self.game.desk.fps = self.frames as f32 / window;
            self.frames = 0;
            self.rate_start = now;
        }
        let taken = Instant::now();
        let camera = &self.game.desk.camera;
        let mesh = self.game.aloft.mesh(&shown.mesh);
        let lens = camera.lens(mesh.anchor, size, self.game.floor(camera, height));
        let target = image.texture.create_view(&Default::default());
        let mut encoder = self.gpu.device.create_command_encoder(&Default::default());
        let picture = Picture {
            report: frame.states[1],
            crafts: self.game.in_sight(),
            woods: self.game.woods.as_ref().filter(|_| !self.game.aloft.away()),
            pose: self.game.pose,
            treads: shown.treads.each_ref().map(|t| &**t),
            scene: self.game.scene(
                &lens,
                mesh,
                &shown.particles,
                (&shown.foam, &shown.swell),
                &shown.imprints,
            ),
            sky: self.game.light(),
            lately: &self.game.lately,
        };
        self.stage
            .draw(&self.gpu, &mut encoder, &target, &self.game.desk, picture)?;
        self.game.desk.learns = self.stage.learns();
        let drawn = Instant::now();
        self.display
            .paint(&self.gpu, encoder, &target, size, overlay);
        self.window.pre_present_notify();
        self.gpu.queue.present(image);
        if let Some(file) = self.log.as_mut() {
            let mut record = crate::trace::desktop(&self.game, &frame, elapsed);
            // Processor time of this frame: panels, world, scene and submission.
            let marks = [now, asked, taken, drawn, Instant::now()];
            let costs = marks
                .windows(2)
                .map(|w| 1000. * (w[1] - w[0]).as_secs_f64());
            record["cpu_ms"] = costs.collect();
            anyhow::ensure!(
                crate::trace::finite(&record),
                "Nonfinite desktop measurement"
            );
            writeln!(file, "{record}")?;
        }
        Ok(())
    }
}
