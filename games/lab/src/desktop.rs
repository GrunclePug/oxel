//! Native desktop event loop. The world steps on its own thread, and each
//! frame draws the moment between two ticks that is due now.
mod detail;
use crate::{
    display::Display,
    field::{Command, Field, Files},
    game::Game,
    making::{Job, Making, Place, Step, Steps, Travels},
    options::Options,
    pad::Reader,
    stage::{Picture, begin},
    stats::Timings,
    tuning::Habits,
};
use anyhow::Result;
use detail::Drawing;
use oxel_ground::systems::{
    clock::Live,
    cores,
    params::{Order, Value},
};
use oxel_ground_render::Driver;
use oxel_ground_render::{Gpu, Meter, texture};
use oxel_input::window::{Pace, Screen};
use oxel_scene_render::plants::Nursery;
use serde_json::Value as Json;
use std::{
    fs::File,
    io::{BufWriter, Write},
    mem::replace,
    panic::resume_unwind,
    sync::{
        Arc, LazyLock,
        atomic::{AtomicBool, Ordering},
        mpsc::{Receiver, Sender, channel},
    },
    time::{Duration, Instant},
};
use wgpu::{CommandEncoder, TextureFormat, TextureUsages, TextureView};
use winit::{
    dpi::LogicalSize,
    event::{ElementState, WindowEvent},
    event_loop::{ActiveEventLoop, EventLoop},
    keyboard::{KeyCode, PhysicalKey},
    window::{Fullscreen, Window},
};

/// Between two pictures of the opening, which leave the processors to those who make the world.
const CALM: Duration = Duration::from_millis(33);

// There is one event loop per process. Only its final close can leave
// speculative CPU work behind, never a change of map or settings.
pub(crate) static CLOSING: LazyLock<Arc<AtomicBool>> = LazyLock::new(Arc::default);

pub(crate) fn closing() -> bool {
    CLOSING.load(Ordering::Relaxed)
}

pub fn run(mut options: Options) -> Result<()> {
    // The time of the start counts from here.
    let steps = Arc::<Steps>::default();
    let habits = Habits::last();
    if std::env::args_os().len() == 1 {
        habits.resume(&mut options);
    }
    // A place that does not exist needs no window.
    options.site()?;
    let event_loop = EventLoop::new()?;
    // The world needs no card, and the driver takes longer to wake than the window to open.
    let instance = Making::start("lab-driver", Driver::default);
    let nursery = Nursery::default();
    let (grows, wood) = channel();
    let world = Making::start("lab-world", {
        let (options, habits, steps) = (options.clone(), habits.clone(), steps.clone());
        let nursery = nursery.clone();
        move || {
            let world = Play::world(&options, &habits, &nursery, &grows, &steps);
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
    let ran = oxel_input::window::run(event_loop, &mut app);
    // Even a window-system error must wait for the last ground writer. Each
    // arrival owns the previous world's farewell until the slot is released.
    app.leave();
    if let Some(last) = app.farewell.take() {
        last.take().unwrap_or_else(|panic| resume_unwind(panic));
    }
    if let Some(begun) = app.begun.take() {
        drop(begun.instance.take());
        drop(begun.world.take());
    }
    ran?;
    if let Some(err) = app.error {
        return Err(err);
    }
    Ok(())
}

type World = (Game, Live<Field>);
/// Tells of the first wood, or that there is none, long before its world is there.
type Wood = Receiver<crate::stage::First>;
/// What goes on before there is a window.
struct Begun {
    instance: Making<Driver>,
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
    /// The window is gone. The last tick and its save must finish.
    farewell: Option<Making<()>>,
    error: Option<anyhow::Error>,
}
impl Application {
    /// No draw owns a save. Let the world close while the last shaders are
    /// still compiling. The card stays with the renderer right to the end.
    fn leave(&mut self) {
        let Some(Session { phase, gpu, .. }) = self.active.take() else {
            return;
        };
        CLOSING.store(true, Ordering::Relaxed);
        gpu.stop_loading();
        self.farewell = Some(Making::start("lab-farewell", move || {
            match phase {
                Phase::Opening(opening) => {
                    if opening.steps.give_up() {
                        // The slot may already be saving its first contact.
                        drop(opening.play.map(Making::take));
                    }
                }
                Phase::Playing(mut play) => {
                    play.note();
                    if let Err(error) = play.finish_log(&gpu) {
                        eprintln!("Could not finish the session log: {error}");
                    }
                    let mut stage = play.stage;
                    let _graphics = Making::start("lab-release", move || {
                        stage.rest();
                        drop(stage);
                        drop(gpu);
                    });
                    // Dropping the rest of Play joins the clock and the
                    // writers of this world and any it travelled through.
                }
            }
        }));
    }
}
impl oxel_input::window::Client for Application {
    fn open_window(&mut self, events: &ActiveEventLoop) {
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
    fn screen(&mut self) -> Option<&mut Screen> {
        self.active.as_mut().map(|s| &mut s.screen)
    }
    fn failed(&mut self, _: &ActiveEventLoop, error: anyhow::Error) {
        self.error = Some(error);
        self.leave();
    }
    fn input(&mut self, _: &ActiveEventLoop, event: WindowEvent) {
        let Some(s) = self.active.as_mut() else {
            return;
        };
        let _ = s.input.on_window_event(&s.screen.window, &event);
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
                            .screen
                            .window
                            .fullscreen()
                            .is_none()
                            .then_some(Fullscreen::Borderless(None));
                        s.screen.window.set_fullscreen(new);
                    }
                    _ => {}
                }
            }
            WindowEvent::Occluded(_) => s.pads.forget(),
            _ => {}
        }
    }
    fn redraw(&mut self, _: &ActiveEventLoop) {
        let Some(s) = self.active.as_mut() else {
            return;
        };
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
    fn pace(&self) -> Pace {
        if let Some(last) = &self.farewell {
            if last.is_there() {
                Pace::Done
            } else {
                Pace::Closing(CALM)
            }
        } else if self
            .active
            .as_ref()
            .is_some_and(|s| matches!(s.phase, Phase::Opening(_)))
        {
            Pace::Opening(CALM)
        } else {
            Pace::Play
        }
    }
}

/// The window with the card and the panels, which is there from the first moment.
struct Session {
    screen: Screen,
    gpu: Gpu,
    input: egui_winit::State,
    display: Display,
    ctrl: bool,
    pads: Reader,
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
/// Keep one row open so even a short session can attach the final GPU
/// results to a picture without breaking readers that expect JSON lines.
struct Log {
    file: BufWriter<File>,
    last: Option<Json>,
}
impl Log {
    fn push(&mut self, next: Option<Json>) -> Result<()> {
        if let Some(record) = replace(&mut self.last, next) {
            anyhow::ensure!(
                crate::trace::finite(&record),
                "Nonfinite desktop measurement"
            );
            writeln!(self.file, "{record}")?;
            self.file.flush()?;
        }
        Ok(())
    }
}

fn read_gpu(meter: &mut Meter, timings: &mut Timings, mut row: Option<&mut Json>) {
    meter.collect(|id, submitted, total, pass| {
        timings.gpu(id, submitted, total, pass);
        if let Some(row) = &mut row {
            let samples = &mut row["gpu_samples"];
            if samples.is_null() {
                *samples = Json::Array(Vec::new());
            }
            samples
                .as_array_mut()
                .expect("the GPU samples are a list")
                .push(serde_json::json!({ "picture":id, "ms":total, "longest":pass }));
        }
    });
}

/// The game, once there is a world to draw.
struct Play {
    sound: crate::sound::Output,
    stage: Drawing,
    game: Game,
    live: Live<Field>,
    orders: Sender<Vec<Command>>,
    travels: Travels,
    rate_start: Instant,
    frames: u32,
    log: Option<Log>,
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
        let surface = instance.instance().create_surface(window.clone())?;
        let mut gpu = crate::memory::open(&instance, Some(&surface))?;
        if let Some(folder) = crate::tuning::config() {
            gpu = gpu.with_cache(folder);
        }
        let (mut screen, format) = Screen::linear(
            window.clone(),
            instance.instance(),
            &gpu.adapter,
            &gpu.device,
            surface,
        )?;
        let display = Display::new(&gpu, format);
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
            let size = screen.size().into();
            Some(Making::start("lab-opening", move || {
                let world = (world, nursery, wood);
                Play::new(&gpu, size, format, (options, habits), world, &steps)
            }))
        };
        screen.reset();
        window.request_redraw();
        Ok(Self {
            screen,
            gpu,
            input,
            display,
            ctrl: false,
            pads: Reader::open(),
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
        let acquire = Instant::now();
        let Some(image) = self.screen.acquire()? else {
            return Ok(());
        };
        let size = self.screen.size().into();
        let (now, interval) = self.screen.tick();
        let elapsed = interval.as_secs_f64();
        let raw = self.input.take_egui_input(&self.screen.window);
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
                self.input.handle_platform_output(&self.screen.window, says);
                self.display
                    .paint(&self.gpu, encoder, &target, size, screen);
                self.screen.present(&self.gpu.queue, image);
                return Ok(());
            }
            Phase::Playing(play) => play,
        };
        self.pads
            .pass(&mut play.game.desk, self.screen.window.has_focus());
        play.resize(&self.display.ctx);
        if play.frames == 0 {
            play.remember(&self.display.ctx);
        }
        play.stage.advance(&self.gpu)?;
        self.display.hud.detail = play.stage.detail(&self.gpu);
        let mut overlay = self.display.ui(raw, &mut play.game, Some(elapsed));
        let says = std::mem::take(&mut overlay.platform_output);
        self.input.handle_platform_output(&self.screen.window, says);
        let asked = Instant::now();
        play.travel(&self.gpu);
        play.frames += 1;
        let window = now.duration_since(play.rate_start).as_secs_f32();
        if window >= 0.45 {
            play.game.desk.fps = play.frames as f32 / window;
            play.frames = 0;
            play.rate_start = now;
        }
        let number = play.game.desk.timings.next();
        let detailed = play.log.is_some()
            || play.game.desk.hud && self.display.hud.panel == Some(crate::hud::Panel::Telemetry);
        let (taken, motion, mut record) = play.paint(
            &self.gpu,
            &mut encoder,
            &target,
            size,
            Some((now, elapsed)),
            detailed,
        )?;
        let drawn = Instant::now();
        let submission = self.display.paint_timed(
            &self.gpu,
            encoder,
            &target,
            size,
            overlay,
            Some(play.stage.meter()),
        );
        let submitted = Instant::now();
        self.screen.present(&self.gpu.queue, image);
        let presented = Instant::now();
        let ms = |span: Duration| span.as_secs_f64() * 1000.;
        let meter = play.stage.meter();
        let passes = meter.cpu_ms();
        let main = [
            ("Acquire", ms(now - acquire)),
            ("Interface", ms(asked - now)),
            ("World", ms(taken - asked)),
            (
                "Scene",
                if passes.is_empty() {
                    ms(drawn - taken)
                } else {
                    0.
                },
            ),
            ("Instruments", ms(submitted - drawn - submission)),
            ("Submit", ms(submission)),
            ("Present", ms(presented - submitted)),
        ];
        let longest = main
            .iter()
            .chain(passes)
            .copied()
            .max_by(|a, b| a.1.total_cmp(&b.1))
            .expect("the window always has laps");
        let stats = &mut play.game.desk.timings;
        stats.present(presented, motion, ms(submitted - now), longest);
        read_gpu(meter, stats, record.as_mut());
        if play.options.start_within.is_none() {
            play.stage.presented();
        }
        if let (Some(log), Some(mut record)) = (&mut play.log, record) {
            // Processor time of this frame: panels, world, scene and submission.
            let marks = [now, asked, taken, drawn, presented];
            let snapshot = stats.stats();
            record["picture"] = number.into();
            record["present_ms"] = snapshot.motion.real_ms.into();
            record["acquire_ms"] = ms(now - acquire).into();
            record["instruments_ms"] = ms(submitted - drawn - submission).into();
            record["submit_ms"] = ms(submission).into();
            record["present_call_ms"] = ms(presented - submitted).into();
            record["timing"] = serde_json::to_value(snapshot)?;
            let costs = marks
                .windows(2)
                .map(|w| 1000. * (w[1] - w[0]).as_secs_f64());
            record["cpu_ms"] = costs.collect();
            record["detail"] = matches!(play.stage, Drawing::Full(_)).into();
            if let Drawing::Full(stage) = &play.stage {
                record["draw_ms"] = serde_json::to_value(stage.renderer.meter.cpu_ms())?;
            }
            log.push(Some(record))?;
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
    fn finish_log(&mut self, gpu: &Gpu) -> Result<()> {
        if let Some(log) = &mut self.log
            && let Some(last) = &mut log.last
        {
            let timings = &mut self.game.desk.timings;
            let meter = self.stage.meter();
            meter.finish_live(gpu);
            read_gpu(meter, timings, Some(last));
            last["timing"] = serde_json::to_value(timings.stats())?;
            log.push(None)?;
        }
        Ok(())
    }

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
        let sound = crate::sound::Output::start();
        let first = crate::first::First::new(gpu, format);
        steps.done(Step::Light);
        // Also if nobody waits any more, or its hands would go on as the program ends.
        let world = world.take().unwrap_or_else(|panic| resume_unwind(panic))?;
        anyhow::ensure!(!steps.are_over(), "nobody waits for this world");
        let (mut game, live) = world;
        let stage = Drawing::new(first?, format, nursery.clone(), wood);
        steps.done(Step::Crafts);
        game.desk.traces = gpu.rays;
        if gpu.supports_ray_reconstruction() {
            game.desk.offer_dlss();
        }
        let mut play = Self {
            sound,
            stage,
            game,
            orders: live.sender(),
            live,
            travels: Travels::new(options.seed, options.session_log.is_some(), nursery),
            rate_start: Instant::now(),
            frames: 0,
            log: options
                .session_log
                .as_ref()
                .map(File::create)
                .transpose()?
                .map(|file| Log {
                    file: BufWriter::new(file),
                    last: None,
                }),
            zoom: 1.,
            habits,
            options,
        };
        let usage = TextureUsages::RENDER_ATTACHMENT;
        let unseen = texture(&gpu.device, "First picture", size, format, usage);
        let mut commands = gpu.device.create_command_encoder(&Default::default());
        let view = unseen.create_view(&Default::default());
        play.paint(gpu, &mut commands, &view, size, None, false)?;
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
        grows: &Sender<crate::stage::First>,
        steps: &Steps,
    ) -> Result<World> {
        let land = &steps.land;
        let site = opts.site()?;
        let (game, mut field) = Game::start(opts, site, Some((habits, land)))?;
        anyhow::ensure!(!steps.are_over(), "nobody waits for this world");
        field.measured = opts.session_log.is_some();
        // Keep the chosen sight distance even in the first, coarser picture.
        field.sees = (game.desk.sees(), game.desk.drawing.quality);
        field.grow();
        let woods = field.report.woods.as_ref();
        let woods = woods.filter(|_| !game.aloft.abroad());
        let (eye, far) = (game.desk.camera.eye(), game.desk.picture.woods.far);
        // Nobody hears it if there is no window.
        let wood = begin((opts.map, woods), eye, far, nursery);
        let _ = grows.send(crate::stage::First::new(&field.report, wood));
        land.begin(Job::Tick);
        let mut files = Files::new(opts, None);
        files.opening = opts.join.is_none().then(|| CLOSING.clone());
        files.last = game.last_save.clone();
        land.begin(Job::Mesh);
        let live = Live::start(field, cores::near_the_cache);
        // The opening mesh is ready. Restore the slot before the first
        // contact, without holding back the window or its first picture.
        anyhow::ensure!(steps.claim_slot(), "nobody waits for this world");
        live.send(vec![Command::Arrive(files)]);
        Ok((game, live))
    }
    /// Sets out for where the player wants to go, and changes over to the new world in one
    /// frame when it is there. Until then the old one goes on.
    fn travel(&mut self, gpu: &Gpu) {
        self.travels.set_out(&mut self.game.desk, &self.orders);
        let stands = self.stage.travel(gpu, self.travels.wood());
        let Some(new) = self.travels.arrive(&mut self.game.desk, stands) else {
            return;
        };
        self.sound.travel();
        self.orders = new.live.sender();
        let old = replace(&mut self.live, new.live);
        // Its last tick may take a while.
        let farewell = Making::start("lab-farewell", move || drop(old));
        let mut news = new.news;
        // Travel always builds a local world, even when the first visit
        // belonged to a server.
        self.options.join = None;
        self.options.together = false;
        let mut files = Files::new(&self.options, Some(farewell));
        files.last = self.game.last_save.clone();
        news.push(Command::Arrive(files));
        let _ = self.orders.send(news);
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
        elapsed: Option<(Instant, f64)>,
        detailed: bool,
    ) -> Result<(Instant, crate::stats::Motion, Option<Json>)> {
        let (floor, headroom) = self.game.pacing_reserve();
        self.live.set_reserve(floor, headroom);
        let boundary = elapsed.map_or_else(Instant::now, |(at, _)| at);
        let elapsed = elapsed.map(|(_, dt)| dt);
        let frame = self.live.frame_at(boundary);
        self.game.show(&frame, elapsed.unwrap_or_default());
        // Beyond the mesh there is no ground to stand on or to point at.
        let shown = frame.picture;
        let height = |p| shown.mesh.height_at(p).unwrap_or(f64::NEG_INFINITY);
        let asked = elapsed.map(|_| self.game.commands(size, height));
        let taken = Instant::now();
        let camera = &self.game.view();
        let mesh = self.game.aloft.mesh(&shown.mesh);
        let lens = camera.lens(mesh.anchor, size, self.game.floor(camera, height));
        if let Some(mut asked) = asked {
            self.sound.listen(&self.game, &lens, &mut asked);
            self.travels.note(&asked);
            // A simulation that ended reports why in the next frame.
            let _ = self.orders.send(asked);
        }
        let picture = Picture {
            report: frame.states[1],
            crafts: self.game.in_sight(),
            woods: self
                .game
                .woods
                .as_ref()
                .filter(|_| !self.game.aloft.abroad()),
            tree_coats: if self.game.aloft.abroad() {
                &[]
            } else {
                &self.game.tree_coats
            },
            things: self
                .game
                .things
                .as_ref()
                .filter(|_| !self.game.aloft.abroad()),
            pose: self.game.pose,
            scene: self.game.scene(
                &lens,
                mesh,
                &shown.particles,
                (&shown.foam, &shown.swell),
                &shown.imprints,
            ),
            sky: self.game.light(),
            lately: &self.game.lately,
            sea: (&shown.wind_sea, shown.wind_flow),
        };
        if elapsed.is_some() {
            self.stage
                .meter()
                .begin_live(encoder, self.game.desk.timings.next(), detailed);
        }
        self.stage.draw(
            gpu,
            encoder,
            target,
            &self.options,
            &self.game.desk,
            picture,
        )?;
        if let Drawing::Full(stage) = &self.stage {
            self.game.desk.visibility = stage.renderer.counts();
            self.game.desk.learns = stage.learns();
            if let Some(active) = &mut self.game.desk.dlss {
                *active = stage.renderer.reconstructs_rays();
            }
        } else if let Some(active) = &mut self.game.desk.dlss {
            *active = false;
        }
        let record = (self.log.as_ref().zip(elapsed))
            .map(|(_, elapsed)| crate::trace::desktop(&self.game, &frame, elapsed));
        let mut motion = crate::stats::Motion {
            simulated_ms: frame.elapsed * 1000.,
            ..Default::default()
        };
        for report in frame.passed.iter().filter(|r| r.applied.is_some()) {
            self.game.desk.timings.step(report.step_cpu_ms);
            motion.steps += 1;
        }
        // Apply UI speed/rate changes after sampling the preceding frame boundary so
        // `Watch::read_at(boundary)` never back-extrapolates across a speed jump.
        self.live.set_speed(self.game.desk.speed());
        self.live.set_rate(self.game.desk.beat());
        Ok((taken, motion, record))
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
        let warning = &mut self.game.desk.resume_error;
        match self.habits.remember(now, Habits::save) {
            Ok(()) => *warning = None,
            Err(e) => {
                let message = format!("Could not remember where to resume play: {e}");
                if warning.as_ref() != Some(&message) {
                    eprintln!("{message}");
                    *warning = Some(message);
                }
            }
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
                anyhow::bail!("this machine has no game")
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
