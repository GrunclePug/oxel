//! The window: real time and input in, pictures out.

use std::sync::Arc;
use std::time::Duration;

use anyhow::{Context as _, anyhow};
use oxel_app::Session;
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
use winit::window::Window;

use crate::frame::View;
use crate::painter::Painter;
use crate::scene::{Client, Hud, Scene, Stage};

/// The longest a frame may advance the game. A longer stall slows it down
/// instead of making it jump.
const MAX_STALL: Duration = Duration::from_millis(66);
/// Just under one tick, so that one call to `advance` runs at most one.
const SLICE: Duration = Duration::from_nanos(16_666_666);

/// Plays `session` in a window until it ends or the player quits, and hands it back.
pub(crate) fn run<S: Scene>(
    mut session: Session<S::Game>,
    client: &Client<<S::Game as Game>::Action>,
    adapter: &AdapterChoice,
    zoom: Option<u32>,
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
    let mut app = App {
        session,
        client,
        adapter,
        stage,
        zoom,
        glass: None,
        seen: None,
        cursor: None,
        alpha: 1.0,
        pause: false,
        quit: false,
        error: None,
    };
    let result = oxel_window::run(events, &mut app).context("run the event loop");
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

struct App<'a, S: Scene> {
    session: Session<S::Game>,
    client: &'a Client<<S::Game as Game>::Action>,
    adapter: &'a AdapterChoice,
    stage: Stage<S>,
    /// The zoom the player picked, if they did.
    zoom: Option<u32>,
    glass: Option<Glass>,
    /// The view of the last picture, which is what the cursor points into.
    seen: Option<View>,
    cursor: Option<Vec2>,
    alpha: f64,
    pause: bool,
    quit: bool,
    error: Option<anyhow::Error>,
}

impl<S: Scene> App<'_, S> {
    fn open(&self, events: &ActiveEventLoop) -> anyhow::Result<Glass> {
        let attributes = Window::default_attributes()
            .with_title(self.client.name)
            .with_inner_size(PhysicalSize::new(1280, 720));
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
            present_mode: wgpu::PresentMode::Fifo,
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
        if !self.pause {
            self.advance(elapsed)?;
        }
        let zoom = self
            .zoom
            .unwrap_or_else(|| self.client.zoom(size.1, &self.stage.art));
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
        let (pause, quit) = (&mut self.pause, &mut self.quit);
        self.stage.draw(
            &self.session,
            self.alpha,
            view,
            |hud| {
                if *pause {
                    match menu(hud) {
                        Some(Choice::Resume) => *pause = false,
                        Some(Choice::Quit) => *quit = true,
                        None => {}
                    }
                }
            },
            |frame, ui| glass.painter.paint(&glass.gpu, &target, frame, ui),
        );
        glass.screen.present(&glass.gpu.queue, image);
        for command in self.stage.ui.take_commands() {
            self.session.command(command);
        }
        Ok(())
    }

    fn key(&mut self, code: KeyCode, down: bool) {
        match code {
            KeyCode::Escape if down => {
                self.pause = !self.pause;
                self.session.release_all();
            }
            KeyCode::Minus | KeyCode::Equal if down => {
                let height = self.seen.map_or(720, |view| view.size.1);
                let now = self
                    .zoom
                    .unwrap_or_else(|| self.client.zoom(height, &self.stage.art));
                let step = if code == KeyCode::Equal { 1 } else { -1 };
                self.zoom = Some(now.saturating_add_signed(step).clamp(1, 16));
            }
            // A key let go during a pause must not stay held after it.
            _ if !self.pause || !down => self.session.input(Input::Key(code), down),
            _ => {}
        }
    }

    fn button(&mut self, button: MouseButton, down: bool) {
        let on_ui = self.pause || self.stage.ui.pointer_over_ui();
        if button == MouseButton::Left && (on_ui || !down) {
            self.stage.ui.on_event(&UiEvent::Primary(down));
        }
        if button == MouseButton::Right && on_ui && down {
            self.stage.ui.on_event(&UiEvent::Secondary);
        }
        if !on_ui || !down {
            self.session.input(Input::Mouse(button), down);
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
            WindowEvent::Focused(false) => self.session.release_all(),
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
                if self.pause || self.stage.ui.pointer_over_ui() {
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

enum Choice {
    Resume,
    Quit,
}

/// The pause menu, over a darkened game.
fn menu(hud: &mut Hud<'_>) -> Option<Choice> {
    let (w, h) = (hud.view.size.0 as f32, hud.view.size.1 as f32);
    let s = hud.ui.scale() as f32;
    hud.list.push_rect([0.0, 0.0, w, h], [0.0, 0.0, 0.0, 0.55]);
    let (width, line) = (180.0 * s, 28.0 * s);
    let height = line * 3.4;
    let (x, y) = ((w - width) / 2.0, (h - height) / 2.0);
    hud.ui
        .panel(hud.list, hud.font, [x, y, width, height], Some("Paused"));
    let mut choice = None;
    for (i, (label, pick)) in [("Resume", Choice::Resume), ("Quit", Choice::Quit)]
        .into_iter()
        .enumerate()
    {
        let top = y + line * (1.1 + i as f32 * 1.1);
        let rect = [x + 10.0 * s, top, width - 20.0 * s, line];
        // Any two ids no game is likely to use.
        let id = 0x7061_7573_6500 + i as u64;
        if hud.ui.button(hud.list, hud.font, id, rect, label) {
            choice = Some(pick);
        }
    }
    choice
}
