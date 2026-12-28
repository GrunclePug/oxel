use super::{Event, Pads, Settings};
use std::{
    sync::mpsc::{Receiver, TryRecvError, sync_channel},
    time::SystemTime,
};

#[expect(
    clippy::disallowed_methods,
    reason = "compare OS input timestamps with focus changes"
)]
fn wall_time() -> SystemTime {
    SystemTime::now()
}

/// So many events wait for a window that does not draw. Then the thread waits too.
const ROOM: usize = 256;

/// The thread that reads the pads. On some systems `gilrs` takes long to open or to answer, and
/// if it does not work at all the game goes on without.
pub struct Reader {
    /// Each with the time at which it happened, which may be long before it comes out here:
    /// what finds no room waits in the system.
    events: Receiver<(SystemTime, Event)>,
    /// What happened until then was not meant for the game.
    missed: SystemTime,
    away: bool,
    /// Let a quiet device thread stop too, even when it has nothing to send.
    #[cfg(feature = "pads")]
    alive: std::sync::Arc<()>,
}
impl Reader {
    pub fn open() -> Self {
        let (tell, events) = sync_channel(ROOM);
        let reader = Self::of(events);
        #[cfg(feature = "pads")]
        native::open(tell, std::sync::Arc::downgrade(&reader.alive));
        #[cfg(not(feature = "pads"))]
        drop(tell);
        reader
    }
    /// Take a timestamped event stream, e.g. from another input backend.
    pub fn of(events: Receiver<(SystemTime, Event)>) -> Self {
        Self {
            events,
            missed: wall_time(),
            away: false,
            #[cfg(feature = "pads")]
            alive: Default::default(),
        }
    }
    /// What happened until now does nothing, since the player was not in the game.
    pub fn forget(&mut self) {
        self.missed = wall_time();
        self.away = false;
    }
    /// Passes on what happened since the last frame.
    pub fn pass<B: Copy>(&mut self, pads: &mut Pads<B>, focused: bool, like: &Settings) {
        // Somebody may have set the clock back.
        let now = wall_time();
        self.missed = if focused && !self.away {
            self.missed.min(now)
        } else {
            now
        };
        self.away = !focused;
        loop {
            match self.events.try_recv() {
                Ok((time, event)) if time <= self.missed => {
                    pads.missed(event, like);
                }
                Ok((_, event)) => pads.queue(event),
                Err(TryRecvError::Empty) => break,
                Err(TryRecvError::Disconnected) => {
                    // It ended, and nobody will say that a trigger is let go.
                    if pads.here() || !pads.queue.is_empty() {
                        let lost = pads.lost || pads.leads;
                        *pads = Pads {
                            lost,
                            ..Pads::default()
                        };
                    }
                    break;
                }
            }
        }
        if !focused {
            pads.overlook(like);
        }
    }
}
#[cfg(feature = "pads")]
#[path = "native.rs"]
mod native;

#[cfg(test)]
mod tests {
    use super::*;
    use crate::pad::{Button, Throttle, What};
    #[test]
    fn refocusing_discards_events_received_while_away() {
        let (tell, events) = sync_channel(2);
        let mut reader = Reader::of(events);
        let mut pads = Pads::<Button>::default();
        let settings = &crate::pad::tests::SETTINGS;
        reader.pass(&mut pads, false, settings);
        tell.send((
            wall_time(),
            Event {
                pad: 1,
                what: What::Down(Button::South),
            },
        ))
        .unwrap();
        reader.pass(&mut pads, true, settings);
        assert!(pads.here());
        assert!(
            pads.next_press(Throttle::Triggers, settings, true, Some)
                .is_none()
        );
    }
}
