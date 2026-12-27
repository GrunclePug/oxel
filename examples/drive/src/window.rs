use super::{Drive, Picture, SIZE, TICK_DT};
use anyhow::{Context, Result};
type Clock = oxel_window::Clock<{ super::TICK_HZ }>;
use oxel_audio::{
    device::Device,
    live::{Playback, Sender},
};
use oxel_ground::Controls;
use oxel_ground_render::Gpu;
use oxel_input::pad::{Button, Pads, Reader, Settings, Throttle::Triggers};
use oxel_machine_sound::{Tick, Traffic};
use oxel_window::{Client, Screen};
use std::{collections::BTreeSet, sync::Arc};
use wgpu::TextureFormat;
use winit::{
    dpi::PhysicalSize,
    event::WindowEvent,
    event_loop::{ActiveEventLoop, EventLoop},
    keyboard::{
        KeyCode::{self, *},
        PhysicalKey,
    },
    window::Window,
};

const LIKE: Settings = Settings {
    dead: 0.12,
    full: 0.95,
    slack: 0.04,
    steers: 1.5,
    pulls: 1.2,
    looks: 1.8,
    press: 0.5,
    takes: 0.1,
    hands: 0.1,
};

struct Windowed {
    screen: Screen,
    picture: Picture,
    clock: Clock,
    reader: Reader,
    pads: Pads<Button>,
    keys: BTreeSet<KeyCode>,
    focused: bool,
    sound: Option<(Device, Sender<Tick<1>>)>,
}

impl Windowed {
    fn open(events: &ActiveEventLoop) -> Result<Self> {
        let attrs = Window::default_attributes()
            .with_title("Pass")
            .with_inner_size(PhysicalSize::new(SIZE[0], SIZE[1]));
        let window = Arc::new(events.create_window(attrs)?);
        let size = window.inner_size();
        let instance = wgpu::Instance::default();
        let surface = instance.create_surface(window.clone())?;
        let gpu = Gpu::new(&instance, Some(&surface))?;
        let mut config = surface
            .get_default_config(&gpu.adapter, size.width.max(1), size.height.max(1))
            .context("no suitable window format")?;
        if let Some(format) = surface
            .get_capabilities(&gpu.adapter)
            .formats
            .into_iter()
            .find(|f| matches!(f, TextureFormat::Bgra8Unorm | TextureFormat::Rgba8Unorm))
        {
            config.format = format;
        }
        let format = config.format;
        let mut screen = Screen::new(window, &instance, &gpu.device, surface, config);
        let picture = Picture::new(gpu, format)?;
        let (send, mut play) = Playback::new(Traffic::<1>::default());
        let sound = Device::open(move |out| play.fill(out))
            .map_err(|e| eprintln!("No sound. {e:#}"))
            .ok()
            .map(|d| (d, send));
        screen.reset();
        Ok(Self {
            screen,
            picture,
            clock: Clock::default(),
            reader: Reader::open(),
            pads: Pads::default(),
            keys: BTreeSet::new(),
            focused: true,
            sound,
        })
    }

    fn frame(&mut self, drive: &mut Drive) -> Result<()> {
        let Some(image) = self.screen.acquire()? else {
            return Ok(());
        };
        let due = self.clock.advance(self.screen.tick().1);
        if self
            .sound
            .as_mut()
            .is_some_and(|(d, _)| d.error().is_some())
        {
            self.sound = None;
        }
        for _ in 0..due.ticks {
            self.reader.pass(&mut self.pads, self.focused, &LIKE);
            while self
                .pads
                .next_press(Triggers, &LIKE, self.focused, Some)
                .is_some()
            {}
            let down = |k| f64::from(self.keys.contains(&k));
            let keys = [down(KeyW) - down(KeyS), down(KeyA) - down(KeyD)];
            let [throttle, steer] = self.pads.grip(Triggers, keys, keys, &LIKE, TICK_DT);
            self.pads.clear_flicks();
            let brake = self.keys.contains(&Space) || self.pads.binding(Button::South).is_some();
            let sound = drive.step(Controls {
                throttle,
                steer,
                brake,
                ..Controls::default()
            });
            if let Some((_, send)) = &mut self.sound {
                send.write(sound);
            }
        }
        self.picture.draw(drive, &image.texture);
        self.screen.present(&self.picture.gpu.queue, image);
        Ok(())
    }
}

struct App {
    drive: Drive,
    live: Option<Windowed>,
    result: Result<()>,
}
impl Client for App {
    fn open_window(&mut self, events: &ActiveEventLoop) {
        if self.live.is_none() {
            match Windowed::open(events) {
                Ok(open) => self.live = Some(open),
                Err(e) => self.failed(events, e),
            }
        }
    }
    fn screen(&mut self) -> Option<&mut Screen> {
        Some(&mut self.live.as_mut()?.screen)
    }
    fn input(&mut self, events: &ActiveEventLoop, event: WindowEvent) {
        let Some(live) = self.live.as_mut() else {
            return;
        };
        match event {
            WindowEvent::CloseRequested => events.exit(),
            WindowEvent::Focused(focused) => {
                live.focused = focused;
                if !focused {
                    live.keys.clear();
                    live.pads.overlook(&LIKE);
                    live.reader.forget();
                }
            }
            WindowEvent::KeyboardInput { event, .. } => {
                if let PhysicalKey::Code(code) = event.physical_key {
                    if event.state.is_pressed() {
                        if code == Escape {
                            events.exit();
                        }
                        live.keys.insert(code);
                    } else {
                        live.keys.remove(&code);
                    }
                }
            }
            _ => {}
        }
    }
    fn redraw(&mut self, events: &ActiveEventLoop) {
        if let Some(live) = self.live.as_mut()
            && let Err(e) = live.frame(&mut self.drive)
        {
            self.failed(events, e);
        }
    }
    fn failed(&mut self, events: &ActiveEventLoop, error: anyhow::Error) {
        self.result = Err(error);
        events.exit();
    }
}

pub fn play(drive: Drive) -> Result<()> {
    let mut app = App {
        drive,
        live: None,
        result: Ok(()),
    };
    oxel_window::run(EventLoop::new()?, &mut app)?;
    app.result
}
