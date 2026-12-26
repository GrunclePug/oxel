//! Native desktop event loop. The world steps on its own thread, and each
//! frame draws the moment between two ticks that is due now.
use crate::{
    display::Display,
    field::{Command, Field},
    game::Game,
    making::{Making, PATIENCE, Place, Step, Steps, Travels},
    options::Options,
    pad::Reader,
    stage::{Picture, Stage, begin},
    tuning::Habits,
    woods::{Ahead, Nursery},
};
use anyhow::{Context, Result, bail};
use oxel_ground::systems::{
    clock::Live,
    cores,
    params::{Order, Value},
};
use oxel_ground_render::{Gpu, texture};
use std::{
    fs::File,
    io::Write,
    mem::replace,
    panic::resume_unwind,
    sync::{
        Arc,
        mpsc::{Receiver, Sender, channel},
    },
    time::{Duration, Instant},
};
use wgpu::{
    CommandEncoder, CurrentSurfaceTexture as SurfaceFrame, Instance, Surface, SurfaceConfiguration,
    TextureFormat, TextureUsages, TextureView,
};
use winit::{
    application::ApplicationHandler,
    dpi::LogicalSize,
    event::{ElementState, WindowEvent},
    event_loop::{ActiveEventLoop, ControlFlow, EventLoop},
    keyboard::{KeyCode, PhysicalKey},
    window::{Fullscreen, Window, WindowId},
};

/// Between two pictures of the opening, which leave the processors to those who make the world.
const CALM: Duration = Duration::from_millis(33);

pub fn run(options: Options) -> Result<()> {
    // The time of the start counts from here.
    let steps = Arc::<Steps>::default();
    // A place that does not exist needs no window.
    options.site()?;
    let event_loop = EventLoop::new()?;
    // The world needs no card, and the driver takes longer to wake than the window to open.
    let instance = Making::start("lab-driver", Instance::default);
    let habits = Habits::last();
    let nursery = Nursery::default();
    let (grows, wood) = channel();
    let world = Making::start("lab-world", {
        let (options, habits, steps) = (options.clone(), habits.clone(), steps.clone());
        let nursery = nursery.clone();
        move || {
            let world = Play::world(&options, &habits, &nursery, &grows);
            steps.done(Step::Ground);
            world
        }
    });
    let mut app = Application {
        options,
        begun: Some(Begun {
            instance,
            world,
            habits,
            nursery,
            wood,
            steps,
        }),
        active: None,
        farewell: None,
        error: None,
    };
    let ran = event_loop.run_app(&mut app);
    // Nobody opened a window. The driver must not be waking when the program ends.
    if let Some(begun) = app.begun.take() {
        drop(begun.instance.take());
    }
    ran?;
    if let Some(err) = app.error {
        return Err(err);
    }
    Ok(())
}

/// With when its ground was there.
type World = (Game, Live<Field>, Instant);
/// Tells of the first wood, or that there is none, long before its world is there.
type Wood = Receiver<Option<Ahead>>;
/// What goes on before there is a window.
struct Begun {
    instance: Making<Instance>,
    world: Making<Result<World>>,
    habits: Habits,
    nursery: Nursery,
    wood: Wood,
    steps: Arc<Steps>,
}
struct Application {
    options: Options,
    begun: Option<Begun>,
    active: Option<Session>,
    /// The window is gone, and somebody waits for those who still use the card.
    farewell: Option<Making<()>>,
    error: Option<anyhow::Error>,
}
impl Application {
    /// Closes the window at once. The driver crashes when the program ends while one of our
    /// threads has it compile shaders, so the end waits for them without a window.
    fn leave(&mut self) {
        let Some(Session { phase, gpu, .. }) = self.active.take() else {
            return;
        };
        self.farewell = Some(Making::start("lab-farewell", move || {
            match phase {
                Phase::Opening(opening) => {
                    opening.steps.give_up();
                    // What it says is of no use to anybody now.
                    drop(opening.play.map(Making::take));
                }
                Phase::Playing(mut play) => {
                    play.note();
                    play.stage.rest();
                }
            }
            drop(gpu);
        }));
    }
}
impl ApplicationHandler for Application {
    fn resumed(&mut self, events: &ActiveEventLoop) {
        let Some(begun) = self.begun.take() else {
            return;
        };
        match Session::open(events, &self.options, begun) {
            Ok(session) => {
                self.active = Some(session);
            }
            Err(e) => {
                self.error = Some(e);
                events.exit();
            }
        }
    }
    fn window_event(&mut self, _: &ActiveEventLoop, id: WindowId, event: WindowEvent) {
        let Some(s) = self.active.as_mut() else {
            return;
        };
        if s.window.id() != id {
            return;
        }
        let _ = s.input.on_window_event(&s.window, &event);
        match event {
            WindowEvent::CloseRequested => self.leave(),
            WindowEvent::Focused(true) => s.pads.forget(),
            WindowEvent::Focused(false) => {
                if let Phase::Playing(play) = &mut s.phase {
                    play.game.desk.lose_focus();
                }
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
                        self.leave();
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
                s.pads.forget();
                s.last = Instant::now();
                if !hidden {
                    s.window.request_redraw();
                }
            }
            WindowEvent::RedrawRequested => {
                if let Err(e) = s.draw() {
                    self.error = Some(e);
                    self.leave();
                } else if let Some(limit) = self.options.start_within
                    && matches!(s.phase, Phase::Playing(_))
                {
                    match s.steps.within(limit) {
                        Ok(words) => println!("{words}"),
                        Err(e) => self.error = Some(e),
                    }
                    self.leave();
                }
            }
            _ => {}
        }
    }
    fn about_to_wait(&mut self, events: &ActiveEventLoop) {
        if let Some(last) = &self.farewell {
            if last.is_there() {
                events.exit();
            }
            events.set_control_flow(ControlFlow::WaitUntil(Instant::now() + CALM));
            return;
        }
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
        } else if let Phase::Opening(_) = s.phase {
            let now = Instant::now();
            let due = s.last + CALM;
            if due <= now {
                s.window.request_redraw();
            }
            let next = if due <= now { now + CALM } else { due };
            events.set_control_flow(ControlFlow::WaitUntil(next));
        } else {
            events.set_control_flow(ControlFlow::Wait);
            s.window.request_redraw();
        }
    }
}

/// The window with the card and the panels, which is there from the first moment.
struct Session {
    instance: Instance,
    surface: Surface<'static>,
    window: Arc<Window>,
    config: SurfaceConfiguration,
    gpu: Gpu,
    input: egui_winit::State,
    display: Display,
    last: Instant,
    hidden: bool,
    dirty: bool,
    ctrl: bool,
    pads: Reader,
    retry: Option<Instant>,
    steps: Arc<Steps>,
    phase: Phase,
}
enum Phase {
    Opening(Opening),
    Playing(Box<Play>),
}
/// The first world and all that draws it are made beside the window.
struct Opening {
    place: Place,
    steps: Arc<Steps>,
    play: Option<Making<Result<Play>>>,
}
/// The game, once there is a world to draw.
struct Play {
    stage: Stage,
    game: Game,
    live: Live<Field>,
    orders: Sender<Vec<Command>>,
    travels: Travels,
    rate_start: Instant,
    frames: u32,
    log: Option<File>,
    /// Size of the panels in the last frame.
    zoom: f32,
    /// What is on the disk, and what the command line says instead.
    habits: Habits,
    options: Options,
}

impl Session {
    fn open(events: &ActiveEventLoop, opts: &Options, begun: Begun) -> Result<Self> {
        let Begun {
            instance,
            world,
            habits,
            nursery,
            wood,
            steps,
        } = begun;
        let window = events.create_window(
            Window::default_attributes()
                .with_title("Oxel Lab")
                .with_inner_size(LogicalSize::new(opts.width, opts.height))
                .with_min_inner_size(LogicalSize::new(640, 400)),
        );
        // The driver wakes up to the end, also when there is no window.
        let instance = instance.take().unwrap_or_else(|panic| resume_unwind(panic));
        let window = Arc::new(window?);
        let size = window.inner_size();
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
        let play = {
            let (gpu, options, steps) = (gpu.clone(), opts.clone(), steps.clone());
            let (size, format) = ([config.width, config.height], config.format);
            Some(Making::start("lab-opening", move || {
                let world = (world, nursery, wood);
                Play::new(&gpu, size, format, (options, habits), world, &steps)
            }))
        };
        window.request_redraw();
        Ok(Self {
            instance,
            surface,
            window,
            config,
            gpu,
            input,
            display,
            last: Instant::now(),
            hidden: false,
            dirty: false,
            ctrl: false,
            pads: Reader::open(),
            retry: None,
            steps: steps.clone(),
            phase: Phase::Opening(Opening {
                place: (opts.map, opts.site()?),
                steps,
                play,
            }),
        })
    }

    fn draw(&mut self) -> Result<()> {
        crate::memory::check()?;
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
        let elapsed = now
            .duration_since(replace(&mut self.last, now))
            .as_secs_f64();
        let raw = self.input.take_egui_input(&self.window);
        let target = image.texture.create_view(&Default::default());
        let mut encoder = self.gpu.device.create_command_encoder(&Default::default());
        self.phase.go_on()?;
        let play = match &mut self.phase {
            Phase::Opening(opening) => {
                let mut screen = self.display.opening(
                    raw,
                    opening.place,
                    &opening.steps,
                    self.gpu.compiling.now(),
                );
                let says = std::mem::take(&mut screen.platform_output);
                self.input.handle_platform_output(&self.window, says);
                self.display
                    .paint(&self.gpu, encoder, &target, size, screen);
                self.window.pre_present_notify();
                self.gpu.queue.present(image);
                return Ok(());
            }
            Phase::Playing(play) => play,
        };
        self.pads.pass(&mut play.game.desk, self.window.has_focus());
        play.resize(&self.display.ctx);
        if play.frames == 0 {
            play.remember(&self.display.ctx);
        }
        let mut overlay = self.display.ui(raw, &mut play.game, Some(elapsed));
        let says = std::mem::take(&mut overlay.platform_output);
        self.input.handle_platform_output(&self.window, says);
        let asked = Instant::now();
        play.travel(&self.gpu);
        play.frames += 1;
        let window = now.duration_since(play.rate_start).as_secs_f32();
        if window >= 0.45 {
            play.game.desk.fps = play.frames as f32 / window;
            play.frames = 0;
            play.rate_start = now;
        }
        let (taken, record) = play.paint(&self.gpu, &mut encoder, &target, size, Some(elapsed))?;
        let drawn = Instant::now();
        self.display
            .paint(&self.gpu, encoder, &target, size, overlay);
        self.window.pre_present_notify();
        self.gpu.queue.present(image);
        if let (Some(file), Some(mut record)) = (&mut play.log, record) {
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
impl Phase {
    /// From the opening to the game, once that is there.
    fn go_on(&mut self) -> Result<()> {
        if let Self::Opening(opening) = self
            && let Some(play) = opening.play.take_if(|p| p.is_there())
        {
            let play = play.take().unwrap_or_else(|panic| resume_unwind(panic))?;
            *self = Self::Playing(Box::new(play));
        }
        Ok(())
    }
}

impl Play {
    /// Makes what draws the world while that is made too, and then the first picture, which
    /// takes longer than any after it.
    fn new(
        gpu: &Gpu,
        size: [u32; 2],
        format: TextureFormat,
        (options, habits): (Options, Habits),
        (world, nursery, wood): (Making<Result<World>>, Nursery, Wood),
        steps: &Steps,
    ) -> Result<Self> {
        let look = (habits.look(&options), options.map);
        let stage = Stage::open(gpu, size, format, look, (nursery.clone(), &wood), steps);
        // Also if nobody waits any more, or its hands would go on as the program ends.
        let world = world.take().unwrap_or_else(|panic| resume_unwind(panic));
        anyhow::ensure!(!steps.are_over(), "nobody waits for this world");
        let (mut stage, (mut game, live, since)) = (stage?, world?);
        stage.grown().stand(gpu, since + PATIENCE);
        game.desk.traces = gpu.rays;
        let mut play = Self {
            stage,
            game,
            orders: live.sender(),
            live,
            travels: Travels::new(options.seed, options.session_log.is_some(), nursery),
            rate_start: Instant::now(),
            frames: 0,
            log: options.session_log.as_ref().map(File::create).transpose()?,
            zoom: 1.,
            habits,
            options,
        };
        let usage = TextureUsages::RENDER_ATTACHMENT;
        let unseen = texture(&gpu.device, "First picture", size, format, usage);
        let mut commands = gpu.device.create_command_encoder(&Default::default());
        let view = unseen.create_view(&Default::default());
        play.paint(gpu, &mut commands, &view, size, None)?;
        gpu.queue.submit([commands.finish()]);
        gpu.wait()?;
        steps.done(Step::Picture);
        play.rate_start = Instant::now();
        Ok(play)
    }
    fn world(
        opts: &Options,
        habits: &Habits,
        nursery: &Nursery,
        grows: &Sender<Option<Ahead>>,
    ) -> Result<World> {
        let site = opts.site()?;
        let mut field = Field::new(opts.map, site, opts.seed, opts.craft);
        field.patient = false;
        field.measured = opts.session_log.is_some();
        let mut game = Game::new(opts, site, &mut field);
        habits.take_up(&mut game.desk, opts);
        if let Some(name) = &opts.configuration {
            // An old one still starts the game, with all in it that still exists.
            for fault in Game::configure(name, &mut game.desk, &mut field)? {
                eprintln!("Configuration {name:?}: {fault}");
            }
        }
        // The first orders will want the same.
        field.sees = (game.desk.sees(), game.desk.quality);
        field.grow();
        let woods = field.report.woods.as_ref();
        let woods = woods.filter(|_| !game.aloft.abroad());
        let (eye, far) = (game.desk.camera.eye(), game.desk.picture.woods.far);
        // Nobody hears it if there is no window.
        let _ = grows.send(begin((opts.map, woods), eye, far, nursery));
        field.warm();
        let live = Live::start(field, cores::near_the_cache);
        Ok((game, live, Instant::now()))
    }
    /// Sets out for where the player wants to go, and changes over to the new world in one
    /// frame when it is there. Until then the old one goes on.
    fn travel(&mut self, gpu: &Gpu) {
        self.travels.set_out(&mut self.game.desk, &self.orders);
        if let Some(wood) = self.travels.wood() {
            self.stage.grown().sow(gpu, wood);
        }
        let stands = self.stage.grown().tend(gpu);
        let Some(new) = self.travels.arrive(&mut self.game.desk, stands) else {
            return;
        };
        self.orders = new.live.sender();
        let old = replace(&mut self.live, new.live);
        // Its last tick may take a while.
        drop(Making::start("lab-farewell", move || drop(old)));
        let _ = self.orders.send(new.news);
        self.game.arrive(new.place);
    }
    /// Draws the moment that is due now, `elapsed` seconds after the last one. Nobody sees or
    /// steers the first picture, which has none before it.
    fn paint(
        &mut self,
        gpu: &Gpu,
        encoder: &mut CommandEncoder,
        target: &TextureView,
        size: [u32; 2],
        elapsed: Option<f64>,
    ) -> Result<(Instant, Option<serde_json::Value>)> {
        self.live.set_speed(self.game.desk.speed());
        self.live.set_rate(self.game.desk.beat());
        let frame = self.live.frame();
        self.game.show(&frame, elapsed.unwrap_or_default());
        // Beyond the mesh there is no ground to stand on or to point at.
        let shown = frame.picture;
        let height = |p| shown.mesh.height_at(p).unwrap_or(f64::NEG_INFINITY);
        if elapsed.is_some() {
            let asked = self.game.commands(size, height);
            self.travels.note(&asked);
            // A simulation that ended reports why in the next frame.
            let _ = self.orders.send(asked);
        }
        let taken = Instant::now();
        let camera = &self.game.view();
        let mesh = self.game.aloft.mesh(&shown.mesh);
        let lens = camera.lens(mesh.anchor, size, self.game.floor(camera, height));
        let picture = Picture {
            report: frame.states[1],
            crafts: self.game.in_sight(),
            woods: self
                .game
                .woods
                .as_ref()
                .filter(|_| !self.game.aloft.abroad()),
            things: self
                .game
                .things
                .as_ref()
                .filter(|_| !self.game.aloft.abroad()),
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
            .draw(gpu, encoder, target, &self.game.desk, picture)?;
        self.game.desk.learns = self.stage.learns();
        let record = (self.log.as_ref().zip(elapsed))
            .map(|(_, elapsed)| crate::trace::desktop(&self.game, &frame, elapsed));
        Ok((taken, record))
    }

    /// Panels as large as the player likes them. The keys of egui, Ctrl with + and -,
    /// count too. Nothing changes under the hand that drags the slider.
    fn resize(&mut self, ctx: &egui::Context) {
        let comfort = &mut self.game.desk.comfort;
        let shown = ctx.zoom_factor();
        if (shown - self.zoom).abs() > 1e-4 {
            let order = Value::Number(f64::from(shown));
            // It has an end in both directions.
            let _ = Order::Set("interface/size".into(), order).obey(comfort);
        }
        if !ctx.input(|i| i.pointer.any_down()) {
            self.zoom = comfort.interface.size as f32;
            ctx.set_zoom_factor(self.zoom);
        }
    }
    /// Notes what the player likes, now and then, when the hand is off.
    fn remember(&mut self, ctx: &egui::Context) {
        if !ctx.input(|i| i.pointer.any_down()) {
            self.note();
        }
    }
    fn note(&mut self) {
        let now = self.habits.next(&mut self.game.desk, &self.options);
        if now != self.habits {
            // A disk that is full does not end a game.
            let _ = now.save();
            self.habits = now;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::thread;

    #[test]
    fn the_opening_lasts_until_the_game_is_there() {
        let map = &crate::maps::MAPS[0];
        let (go, wait) = channel::<()>();
        let mut phase = Phase::Opening(Opening {
            place: (map, &map.sites[0]),
            steps: Arc::default(),
            play: Some(Making::start("test", move || {
                wait.recv()?;
                bail!("this machine has no game")
            })),
        });
        for _ in 0..3 {
            phase.go_on().unwrap();
            assert!(matches!(phase, Phase::Opening(_)));
        }
        go.send(()).unwrap();
        while phase.go_on().is_ok() {
            thread::yield_now();
        }
    }
}
