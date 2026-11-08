//! Camera paths for the crawl metric (SPEC 8.5). Each is a pure function of the
//! frame number at 60 frames per second.

use oxel_core::CameraState;
use oxel_core::glam::DVec3;
use oxel_core::libm;

use crate::hall::{CORRIDOR_HALF_WIDTH, CORRIDOR_PIVOT};

/// A named camera path.
pub struct Path {
    /// Name, as used on the command line.
    pub name: &'static str,
    /// Number of frames.
    pub frames: u32,
    /// The camera at a frame.
    pub camera: fn(u32) -> CameraState,
}

/// Every path, in report order.
pub const PATHS: &[Path] = &[
    Path {
        name: "idle",
        frames: 120,
        camera: idle,
    },
    Path {
        name: "yaw-slow",
        frames: 600,
        camera: yaw_slow,
    },
    Path {
        name: "yaw-medium",
        frames: 300,
        camera: yaw_medium,
    },
    Path {
        name: "yaw-fast",
        frames: 120,
        camera: yaw_fast,
    },
    Path {
        name: "pitch",
        frames: 300,
        camera: pitch,
    },
    Path {
        name: "yaw-pitched",
        frames: 300,
        camera: yaw_pitched,
    },
    Path {
        name: "roll",
        frames: 200,
        camera: roll,
    },
    Path {
        name: "strafe",
        frames: 300,
        camera: strafe,
    },
    Path {
        name: "walk",
        frames: 300,
        camera: walk,
    },
    Path {
        name: "orbit-slow",
        frames: 300,
        camera: orbit_slow,
    },
    Path {
        name: "orbit-medium",
        frames: 300,
        camera: orbit_medium,
    },
    Path {
        name: "orbit-tight",
        frames: 300,
        camera: orbit_tight,
    },
    Path {
        name: "play",
        frames: 1200,
        camera: play,
    },
];

/// The path kinds the targets (SPEC 8.6) group by.
pub fn kind(name: &str) -> &'static str {
    match name {
        "idle" => "idle",
        "strafe" | "walk" => "translation",
        n if n.starts_with("orbit") => "orbit",
        "play" => "play",
        _ => "rotation",
    }
}

// Paths start at yaw 3.3 degrees: 3.0 sits exactly between 2-degree lattice
// steps, so the first anchor would hinge on rounding.
const START: DVec3 = DVec3::new(0.3, 1.6, 6.0);

fn deg(d: f64) -> f64 {
    d.to_radians()
}

fn t(i: u32) -> f64 {
    f64::from(i)
}

fn look(pos: DVec3, yaw: f64, pitch: f64, roll: f64) -> CameraState {
    CameraState {
        pos,
        yaw,
        pitch,
        roll,
        ..Default::default()
    }
}

fn idle(_: u32) -> CameraState {
    look(START, deg(3.3), 0.0, 0.0)
}

fn yaw_slow(i: u32) -> CameraState {
    look(START, deg(3.3 + 0.05 * t(i)), 0.0, 0.0)
}

fn yaw_medium(i: u32) -> CameraState {
    look(START, deg(3.3 + 0.4 * t(i)), 0.0, 0.0)
}

fn yaw_fast(i: u32) -> CameraState {
    look(START, deg(3.3 + 3.0 * t(i)), 0.0, 0.0)
}

fn pitch(i: u32) -> CameraState {
    look(START, deg(3.3), deg(-45.0 + 0.3 * t(i)), 0.0)
}

fn yaw_pitched(i: u32) -> CameraState {
    look(START, deg(3.3 + 0.4 * t(i)), deg(-40.0), 0.0)
}

fn roll(i: u32) -> CameraState {
    // -15 to +15 and back at 0.3 degrees per frame.
    let phase = t(i % 200);
    let r = if phase < 100.0 {
        -15.0 + 0.3 * phase
    } else {
        15.0 - 0.3 * (phase - 100.0)
    };
    look(START, deg(3.3), 0.0, deg(r))
}

fn strafe(i: u32) -> CameraState {
    // Facing the left wall (inner face at x = -6) from 2 m away, sliding along it at 1 m/s.
    look(
        DVec3::new(-4.0, 1.6, 8.0 - t(i) / 60.0),
        deg(90.0),
        0.0,
        0.0,
    )
}

fn walk(i: u32) -> CameraState {
    look(
        DVec3::new(0.3, 1.6, 8.0 - 4.0 * t(i) / 60.0),
        deg(3.3),
        0.0,
        0.0,
    )
}

/// A third-person camera orbiting `pivot` at `boom` metres, looking at it.
fn orbit(pivot: DVec3, yaw: f64, pitch: f64, boom: f64) -> CameraState {
    let cam = look(pivot, yaw, pitch, 0.0);
    let forward = cam.rotation() * DVec3::NEG_Z;
    look(pivot - forward * boom, yaw, pitch, 0.0)
}

fn orbit_slow(i: u32) -> CameraState {
    orbit(
        DVec3::new(1.0, 1.6, -5.0),
        deg(10.0 + 0.1 * t(i)),
        deg(-15.0),
        3.0,
    )
}

fn orbit_medium(i: u32) -> CameraState {
    orbit(
        DVec3::new(1.0, 1.6, -5.0),
        deg(10.0 + 0.4 * t(i)),
        deg(-15.0),
        3.0,
    )
}

fn orbit_tight(i: u32) -> CameraState {
    // In the 2 m corridor, the boom shortens so the camera stays 0.2 m off the walls.
    let yaw = deg(0.4 * t(i));
    let back = DVec3::new(libm::sin(yaw), 0.0, libm::cos(yaw));
    let room = (CORRIDOR_HALF_WIDTH - 0.2) / back.x.abs().max(1e-6);
    orbit(CORRIDOR_PIVOT, yaw, deg(-10.0), room.min(3.0))
}

fn play(i: u32) -> CameraState {
    // Walking up the hall and back while looking around, as a player might.
    let s = t(i) / 60.0;
    let z = if s < 10.0 {
        8.0 - 2.0 * s
    } else {
        -12.0 + 2.0 * (s - 10.0)
    };
    let yaw = 25.0 * libm::sin(s * 0.7) + 6.0 * s;
    let pitch = 10.0 * libm::sin(s * 1.1);
    look(
        DVec3::new(0.8 * libm::sin(s * 0.4), 1.6, z),
        deg(yaw),
        deg(pitch),
        0.0,
    )
}
