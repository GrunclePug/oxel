use super::{Drive, Picture, SIZE, TICK_HZ};
use anyhow::Result;
use oxel_audio::{device::Device, live::Sender};
use oxel_ground::Controls;
use oxel_ground_render::Gpu;
use oxel_input::window::{Play, Screen};
use oxel_input::{
    Controller,
    pad::{Button::South, Throttle::Triggers},
};
use oxel_machine_sound::{Tick, Traffic};
use winit::{
    dpi::PhysicalSize, event::WindowEvent, event_loop::ActiveEventLoop, keyboard::KeyCode::*,
    window::Window,
};

pub fn play(drive: Drive) -> Result<()> {
    let attrs = Window::default_attributes()
        .with_title("Pass")
        .with_inner_size(PhysicalSize::new(SIZE[0], SIZE[1]));
    oxel_input::window::play::<TICK_HZ, _>(attrs, |window| {
        let instance = wgpu::Instance::default();
        let surface = instance.create_surface(window.clone())?;
        let gpu = Gpu::new(&instance, Some(&surface))?;
        let (screen, format) =
            Screen::linear(window, &instance, &gpu.adapter, &gpu.device, surface)?;
        let queue = gpu.queue.clone();
        let picture = Picture::new(gpu, format, screen.size().into(), drive.sedan)?;
        let sound = Device::play(Traffic::default())
            .map_err(|e| eprintln!("No sound. {e:#}"))
            .ok();
        Ok((
            screen,
            queue,
            Game {
                drive,
                picture,
                sound,
                input: Controller::open(),
            },
        ))
    })
}

struct Game {
    drive: Drive,
    picture: Picture,
    input: Controller,
    sound: Option<(Device, Sender<Tick<1>>)>,
}

impl Play for Game {
    fn input(&mut self, events: &ActiveEventLoop, event: WindowEvent) {
        if let WindowEvent::KeyboardInput { event: key, .. } = &event
            && key.physical_key == Escape
            && key.state.is_pressed()
        {
            events.exit();
        }
        self.input.input(&event);
    }
    fn step(&mut self, dt: f64) {
        let ([throttle, steer], [brake]) =
            self.input
                .sample(Triggers, [[KeyW, KeyS], [KeyA, KeyD]], [(Space, South)], dt);
        let tick = self.drive.step(
            Controls {
                throttle,
                steer,
                brake,
                ..Controls::default()
            },
            dt,
        );
        if let Some((device, send)) = &mut self.sound {
            if device.error().is_some() {
                self.sound = None;
            } else {
                send.write(tick);
            }
        }
    }
    fn draw(&mut self, target: &wgpu::Texture) -> Result<()> {
        self.picture.draw(&self.drive, target);
        Ok(())
    }
}
