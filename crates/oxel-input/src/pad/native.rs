use super::{Event, wall_time};
use crate::pad::{Axis, Button, What};
use gilrs::{
    Axis as Named, Button as Physical, EventType, GilrsBuilder,
    ev::filter::{Filter, axis_dpad_to_button},
};
use std::{
    sync::mpsc::SyncSender,
    thread,
    time::{Duration, Instant, SystemTime},
};

/// How long the thread waits for the next event.
const WAIT: Duration = Duration::from_millis(250);
/// And between two looks, on systems where `gilrs` does not wait.
const LOOK: Duration = Duration::from_millis(4);

pub(super) fn open(tell: SyncSender<(SystemTime, Event)>, alive: std::sync::Weak<()>) {
    let thread = thread::Builder::new().name("oxel-pads".into());
    if let Err(e) = thread.spawn(move || read(&tell, &alive)) {
        eprintln!("No gamepads: {e}");
    }
}

fn button(physical: Physical) -> Option<Button> {
    Some(match physical {
        Physical::South => Button::South,
        Physical::East => Button::East,
        Physical::North => Button::North,
        Physical::West => Button::West,
        Physical::C => Button::C,
        Physical::Z => Button::Z,
        Physical::LeftTrigger => Button::LeftTrigger,
        Physical::LeftTrigger2 => Button::LeftTrigger2,
        Physical::RightTrigger => Button::RightTrigger,
        Physical::RightTrigger2 => Button::RightTrigger2,
        Physical::Select => Button::Select,
        Physical::Start => Button::Start,
        Physical::Mode => Button::Mode,
        Physical::LeftThumb => Button::LeftThumb,
        Physical::RightThumb => Button::RightThumb,
        Physical::DPadUp => Button::DPadUp,
        Physical::DPadDown => Button::DPadDown,
        Physical::DPadLeft => Button::DPadLeft,
        Physical::DPadRight => Button::DPadRight,
        Physical::Unknown => return None,
    })
}

/// Of an axis with a name of `gilrs`. Pads that it does not know have their triggers on Z, or
/// the right stick if there is no other one.
fn axis(named: Named, to: f64, has_right: bool) -> Option<(Axis, f64)> {
    Some(match named {
        Named::LeftStickX => (Axis::LeftX, to),
        Named::LeftStickY => (Axis::LeftY, to),
        Named::RightStickX => (Axis::RightX, to),
        Named::RightStickY => (Axis::RightY, to),
        Named::LeftZ if has_right => (Axis::LeftTrigger, 0.5 * (to + 1.)),
        Named::RightZ if has_right => (Axis::RightTrigger, 0.5 * (to + 1.)),
        Named::LeftZ => (Axis::RightX, to),
        // Down is ahead there.
        Named::RightZ => (Axis::RightY, -to),
        _ => return None,
    })
}
/// Some keyboards have a part for volume and sleep that calls itself a joystick.
fn plays(pad: &gilrs::Gamepad<'_>) -> bool {
    pad.axis_code(Named::LeftStickX).is_some() && pad.button_code(Physical::South).is_some()
}
#[expect(
    clippy::disallowed_methods,
    reason = "pace the OS poll on nonblocking backends"
)]
fn read(tell: &SyncSender<(SystemTime, Event)>, alive: &std::sync::Weak<()>) {
    // Dead zones are for the player to choose, so its filters stay out.
    let pads = GilrsBuilder::new()
        .with_default_filters(false)
        .set_update_state(false)
        .with_force_feedback(false)
        .build();
    let mut pads = match pads {
        Ok(pads) => pads,
        Err(e) => {
            eprintln!("No gamepads: {e}");
            return;
        }
    };
    for (id, _) in pads.gamepads().filter(|(_, pad)| plays(pad)) {
        let (pad, what) = (id.into(), What::Comes);
        if tell.send((wall_time(), Event { pad, what })).is_err() {
            return;
        }
    }
    while alive.strong_count() > 0 {
        let asked = Instant::now();
        let event = pads.next_event_blocking(Some(WAIT));
        let idle = event.is_none();
        let Some(event) = event.filter_ev(&axis_dpad_to_button, &mut pads) else {
            if idle && asked.elapsed() < LOOK {
                thread::sleep(LOOK);
            }
            continue;
        };
        pads.update(&event);
        if !matches!(event.event, EventType::Disconnected) && !plays(&pads.gamepad(event.id)) {
            continue;
        }
        let trigger = |b| match b {
            Physical::LeftTrigger2 => Some(Axis::LeftTrigger),
            Physical::RightTrigger2 => Some(Axis::RightTrigger),
            _ => None,
        };
        let what = match event.event {
            EventType::Connected => Some(What::Comes),
            EventType::Disconnected => Some(What::Goes),
            EventType::ButtonPressed(b, _) if trigger(b).is_none() => button(b).map(What::Down),
            EventType::ButtonReleased(b, _) if trigger(b).is_none() => button(b).map(What::Up),
            // Also of one that is only on or off.
            EventType::ButtonChanged(b, to, _) => {
                trigger(b).map(|axis| What::Moves(axis, to.into()))
            }
            EventType::AxisChanged(named, to, _) => {
                let has_right = pads.gamepad(event.id).axis_code(Named::RightStickX);
                axis(named, to.into(), has_right.is_some()).map(|(axis, to)| What::Moves(axis, to))
            }
            _ => None,
        };
        let pad = event.id.into();
        if let Some(what) = what
            && tell.send((event.time, Event { pad, what })).is_err()
        {
            return;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    const GAS: Axis = Axis::RightTrigger;
    const BACK: Axis = Axis::LeftTrigger;
    #[test]
    fn triggers_of_unknown_pads_and_sticks_on_z_are_told_apart() {
        assert_eq!(axis(Named::RightZ, -1., true), Some((GAS, 0.)));
        assert_eq!(axis(Named::LeftZ, 1., true), Some((BACK, 1.)));
        assert_eq!(axis(Named::LeftZ, 0.5, false), Some((Axis::RightX, 0.5)));
        assert_eq!(axis(Named::RightZ, 0.5, false), Some((Axis::RightY, -0.5)));
    }
}
