//! A single window for games that draw once per redraw and advance a fixed clock.
//! Use [Client] directly for loading screens or a simulation on another thread.
use crate::window::{Client, Clock, Screen};
use anyhow::Result;
use std::sync::Arc;
use wgpu::{Queue, Texture};
use winit::{
    event::{DeviceEvent, WindowEvent},
    event_loop::{ActiveEventLoop, EventLoop},
    window::{Window, WindowAttributes},
};

/// A game keeps its renderer and the state it draws together.
pub trait Play {
    /// Focus and input events arrive before the next tick.
    fn input(&mut self, events: &ActiveEventLoop, event: WindowEvent);
    /// Raw mouse motion, for a game that holds the pointer.
    fn device(&mut self, _event: DeviceEvent) {}
    /// Seconds of simulation. A slow picture can bring more than one tick.
    fn step(&mut self, dt: f64);
    /// Submit the frame. The host presents it.
    fn draw(&mut self, target: &Texture) -> Result<()>;
}

/// Open a game on its first resume. Return the queue used to draw to the screen.
/// The window can close before the game has drawn anything.
pub fn play<const HZ: u32, G: Play>(
    attributes: WindowAttributes,
    open: impl FnOnce(Arc<Window>) -> Result<(Screen, Queue, G)>,
) -> Result<()> {
    let mut app = App {
        open: Some((attributes, open)),
        live: None,
        clock: Clock::<HZ>::default(),
        result: Ok(()),
    };
    crate::window::run(EventLoop::new()?, &mut app)?;
    app.result
}

struct App<const HZ: u32, G, F> {
    open: Option<(WindowAttributes, F)>,
    live: Option<(Screen, Queue, G)>,
    clock: Clock<HZ>,
    result: Result<()>,
}

impl<const HZ: u32, G: Play, F: FnOnce(Arc<Window>) -> Result<(Screen, Queue, G)>> Client
    for App<HZ, G, F>
{
    fn open_window(&mut self, events: &ActiveEventLoop) {
        let Some((attributes, open)) = self.open.take() else {
            return;
        };
        let make = || open(Arc::new(events.create_window(attributes)?));
        match make() {
            Ok((mut screen, queue, game)) => {
                screen.reset();
                self.live = Some((screen, queue, game));
            }
            Err(error) => self.failed(events, error),
        }
    }
    fn screen(&mut self) -> Option<&mut Screen> {
        self.live.as_mut().map(|live| &mut live.0)
    }
    fn input(&mut self, events: &ActiveEventLoop, event: WindowEvent) {
        if matches!(event, WindowEvent::CloseRequested) {
            self.live = None;
            events.exit();
        } else if let Some((_, _, game)) = &mut self.live {
            game.input(events, event);
            if events.exiting() {
                self.live = None;
            }
        }
    }
    fn device(&mut self, event: DeviceEvent) {
        if let Some((_, _, game)) = &mut self.live {
            game.device(event);
        }
    }
    fn redraw(&mut self, events: &ActiveEventLoop) {
        let Some((screen, queue, game)) = &mut self.live else {
            return;
        };
        let mut frame = || -> Result<()> {
            let Some(image) = screen.acquire()? else {
                return Ok(());
            };
            let due = self.clock.advance(screen.tick().1);
            for _ in 0..due.ticks {
                game.step(Clock::<HZ>::STEP);
            }
            game.draw(&image.texture)?;
            screen.present(queue, image);
            Ok(())
        };
        if let Err(error) = frame() {
            self.failed(events, error);
        }
    }
    fn failed(&mut self, events: &ActiveEventLoop, error: anyhow::Error) {
        self.live = None;
        if self.result.is_ok() {
            self.result = Err(error);
        }
        events.exit();
    }
}
