//! One native window. The client owns the game clock and decides what to
//! draw. This loop owns redraw pacing, input focus and the surface lifetime.
mod clock;
mod play;
pub use play::{Play, play};
mod screen;
pub use clock::{Clock, Due, MAX_TICKS_PER_FRAME};

use oxel_input::router::Focus;
pub use screen::Screen;
use std::time::{Duration, Instant};
use winit::{
    application::ApplicationHandler,
    event::{DeviceEvent, DeviceId, WindowEvent},
    event_loop::{ActiveEventLoop, ControlFlow, EventLoop},
    window::WindowId,
};

#[expect(
    clippy::disallowed_methods,
    reason = "measure frame intervals outside the simulation"
)]
fn now() -> Instant {
    Instant::now()
}

/// The interval between pictures while opening, or checks while closing.
/// In play the swap chain sets the pace.
#[derive(Default)]
pub enum Pace {
    #[default]
    Play,
    Opening(Duration),
    Closing(Duration),
    Done,
}

pub trait Client {
    fn open_window(&mut self, events: &ActiveEventLoop);
    fn screen(&mut self) -> Option<&mut Screen>;
    fn input(&mut self, events: &ActiveEventLoop, event: WindowEvent);
    fn device(&mut self, _event: DeviceEvent) {}
    /// Advance the fixed clock or sample a picture from the simulation thread.
    /// Read the interval from Screen::tick when the picture is actually due.
    fn redraw(&mut self, events: &ActiveEventLoop);
    fn failed(&mut self, events: &ActiveEventLoop, error: anyhow::Error);
    fn pace(&self) -> Pace {
        Pace::Play
    }
}

pub fn run(
    events: EventLoop<()>,
    client: &mut impl Client,
) -> Result<(), winit::error::EventLoopError> {
    events.set_control_flow(ControlFlow::Wait);
    events.run_app(&mut Shell {
        client,
        focus: Focus::default(),
    })
}

struct Shell<'a, C> {
    client: &'a mut C,
    focus: Focus,
}

impl<C: Client> ApplicationHandler for Shell<'_, C> {
    fn resumed(&mut self, events: &ActiveEventLoop) {
        self.client.open_window(events);
    }

    fn window_event(&mut self, events: &ActiveEventLoop, id: WindowId, event: WindowEvent) {
        let Some(screen) = self.client.screen() else {
            return;
        };
        if screen.window.id() != id || !self.focus.accepts(&event) {
            return;
        }
        match event {
            WindowEvent::RedrawRequested => {
                match screen.prepare(now()) {
                    Ok(true) => self.client.redraw(events),
                    Ok(false) => {}
                    Err(error) => self.client.failed(events, error),
                }
                return;
            }
            WindowEvent::Resized(size) => screen.resize(size),
            WindowEvent::Occluded(hidden) => screen.occluded(hidden),
            _ => {}
        }
        self.client.input(events, event);
    }

    fn device_event(&mut self, _: &ActiveEventLoop, _: DeviceId, event: DeviceEvent) {
        self.client.device(event);
    }

    fn about_to_wait(&mut self, events: &ActiveEventLoop) {
        if events.exiting() {
            return;
        }
        let pace = self.client.pace();
        let time = now();
        let flow = match pace {
            Pace::Done => return events.exit(),
            Pace::Closing(interval) => ControlFlow::WaitUntil(time + interval),
            _ => {
                let Some(screen) = self.client.screen() else {
                    return;
                };
                if let Err(error) = screen.check() {
                    // The lab may need another turn to finish closing its workers.
                    events.set_control_flow(ControlFlow::Poll);
                    return self.client.failed(events, error);
                }
                let (request, flow) = screen.schedule(pace, time);
                if request {
                    screen.window.request_redraw();
                }
                flow
            }
        };
        events.set_control_flow(flow);
    }
}
