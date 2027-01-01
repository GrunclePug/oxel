use crate::{
    game::{Game, Input, START},
    picture::{Gpu, Picture},
};
use anyhow::Result;
use oxel_input::window::{Play, Screen};
use std::{
    collections::{BTreeSet, VecDeque},
    sync::Arc,
    time::Instant,
};
use winit::{
    dpi::PhysicalSize,
    event::{DeviceEvent, ElementState, MouseButton, MouseScrollDelta, WindowEvent},
    event_loop::ActiveEventLoop,
    keyboard::{KeyCode, KeyCode::*, PhysicalKey},
    window::{CursorGrabMode, Window},
};

pub fn play(game: Game, size: [u32; 2]) -> Result<()> {
    let attributes = Window::default_attributes()
        .with_title("Drill")
        .with_inner_size(PhysicalSize::new(size[0], size[1]));
    oxel_input::window::play::<60, _>(attributes, |window| {
        let instance = wgpu::Instance::default();
        let surface = instance.create_surface(window.clone())?;
        let gpu = Gpu::new(&instance, Some(&surface))?;
        let (screen, format) = Screen::linear(
            window.clone(),
            &instance,
            &gpu.adapter,
            &gpu.device,
            surface,
        )?;
        let queue = gpu.queue.clone();
        let hands = Hands {
            game,
            picture: Picture::new(gpu, format),
            window,
            held: BTreeSet::new(),
            drill: false,
            mouse: false,
            frames: VecDeque::new(),
            last: None,
        };
        Ok((screen, queue, hands))
    })
}

struct Hands {
    game: Game,
    picture: Picture,
    window: Arc<Window>,
    held: BTreeSet<KeyCode>,
    drill: bool,
    /// The mouse turns the view.
    mouse: bool,
    frames: VecDeque<f64>,
    last: Option<Instant>,
}

impl Drop for Hands {
    fn drop(&mut self) {
        if let Err(e) = self.game.close() {
            eprintln!("The last holes are not saved. {e:#}");
        }
    }
}

impl Hands {
    fn fly(&mut self, dt: f64) {
        let axis = |plus, minus| {
            f64::from(u8::from(self.held.contains(&plus)))
                - f64::from(u8::from(self.held.contains(&minus)))
        };
        let input = Input {
            go: [axis(KeyD, KeyA), axis(KeyW, KeyS), axis(Space, ControlLeft)],
            fast: self.held.contains(&ShiftLeft),
            drill: self.drill,
        };
        self.game.step(input, dt);
    }

    fn grab(&mut self, on: bool) {
        self.mouse = on
            && self
                .window
                .set_cursor_grab(CursorGrabMode::Locked)
                .or_else(|_| self.window.set_cursor_grab(CursorGrabMode::Confined))
                .is_ok();
        if !self.mouse {
            let _ = self.window.set_cursor_grab(CursorGrabMode::None);
            self.held.clear();
            self.drill = false;
        }
        self.window.set_cursor_visible(!self.mouse);
    }

    fn press(&mut self, events: &ActiveEventLoop, key: KeyCode) {
        let game = &mut self.game;
        match key {
            Escape if self.mouse => self.grab(false),
            Escape => events.exit(),
            KeyB => game.marks ^= true,
            KeyG => game.ghost ^= true,
            KeyH => game.help ^= true,
            KeyT => {
                // Four thousand times farther with every jump.
                let far = game.cube[0]
                    .abs()
                    .max(256)
                    .saturating_mul(4096)
                    .min(1 << 110);
                game.jump([far, 0, 0]);
                (game.at, ..) = START;
            }
            KeyR => {
                game.jump([0; 3]);
                (game.at, game.yaw, game.pitch) = START;
            }
            Digit1 => game.radius = 0.75,
            Digit2 => game.radius = 1.5,
            Digit3 => game.radius = 3.,
            Digit4 => game.radius = 6.,
            _ => {}
        }
    }
}

impl Play for Hands {
    fn input(&mut self, events: &ActiveEventLoop, event: WindowEvent) {
        match event {
            WindowEvent::Focused(false) => self.grab(false),
            WindowEvent::MouseInput {
                state,
                button: MouseButton::Left,
                ..
            } => {
                if self.mouse {
                    self.drill = state.is_pressed();
                } else if state.is_pressed() {
                    self.grab(true);
                }
            }
            WindowEvent::MouseWheel { delta, .. } => {
                let turns = match delta {
                    MouseScrollDelta::LineDelta(_, y) => f64::from(y),
                    MouseScrollDelta::PixelDelta(p) => p.y / 50.,
                };
                let speed = self.game.speed * libm::pow(1.25, turns);
                self.game.speed = speed.clamp(1., 100_000.);
            }
            WindowEvent::KeyboardInput { event: key, .. } => {
                let PhysicalKey::Code(code) = key.physical_key else {
                    return;
                };
                if key.state == ElementState::Released {
                    self.held.remove(&code);
                } else if !key.repeat {
                    self.held.insert(code);
                    self.press(events, code);
                }
            }
            _ => {}
        }
    }

    fn device(&mut self, event: DeviceEvent) {
        if let DeviceEvent::MouseMotion { delta: (x, y) } = event
            && self.mouse
        {
            self.game.turn(x * 0.0018, -y * 0.0018);
        }
    }

    /// Each picture moves by the time that passed, see `draw`.
    fn step(&mut self, _: f64) {}

    #[expect(clippy::disallowed_methods, reason = "shows how long pictures take")]
    fn draw(&mut self, target: &wgpu::Texture) -> Result<()> {
        let now = Instant::now();
        if let Some(last) = self.last.replace(now) {
            let passed = (now - last).as_secs_f64();
            // After a hitch the way goes on from here, not in one leap.
            self.fly(passed.min(0.1));
            self.frames.push_back(passed * 1e3);
            if self.frames.len() > 240 {
                self.frames.pop_front();
            }
            let mut sorted: Vec<_> = self.frames.iter().copied().collect();
            sorted.sort_by(f64::total_cmp);
            self.game.picture_ms = [sorted[sorted.len() / 2], sorted[sorted.len() - 1]];
        }
        let picture = &mut self.picture;
        self.game.stream(|level, part| picture.upload(level, part));
        self.picture.draw(&self.game, target);
        Ok(())
    }
}
