//! A powered through-socket on a sliding spindle. The motor acts on the
//! socket. Only its six flats can pass that torque to the nut.
use super::{HANGS, LARGER, PLATE};
use crate::scenes::{scene::Form, skin};
use glam::{DQuat as Q, DVec3 as V};
use oxel_bodies::bolts::{
    Assembly,
    contact::Pile,
    hex::{Hex, Jaws},
    law::{Face, Hold, Law, Turn},
    mesh::{self, Shape},
    part::{Mass, Part},
};
use std::f64::consts::TAU;

/// In bolt coordinates +Y points down. The annular tray catches the plate
/// and leaves the middle clear for the spindle and falling nut.
const TRAY: f64 = 0.115;
const FLOOR: f64 = HANGS / LARGER;
const OUTER: f64 = 0.016;
const HALF: f64 = 0.0035;

pub(super) struct Drive {
    pub spindle: usize,
    motor: usize,
    pub socket: Form,
    pub tray: Form,
}

impl Drive {
    pub fn fit(assembly: &mut Assembly) -> Self {
        assembly.wake(0);
        let nut = &assembly.nuts[0];
        let (bolt, joint) = (nut.bolt, nut.joint);
        let (base, plate) = (assembly.base, assembly.plate);
        let all = &mut assembly.all;
        let n = all.parts[bolt.nut];
        let mass = 0.08;
        let inertia = mass * OUTER * OUTER;
        let spindle = all.add(Part::new(
            n.at,
            n.turn,
            Mass::Own(mass, V::new(0.5, 1., 0.5) * inertia),
        ));
        // A bearing centred on the bolt axis, free to spin and slide.
        let mut guide = Hold::new(V::ZERO, Q::IDENTITY, V::new(2e4, 0., 2e4), [0., 10.]);
        guide.damps = 0.002;
        all.link(spindle, base, Law::Hold(guide));
        // A spring from the lower plate carries the sliding bearing. The nut
        // has no such link and can fall straight through the open socket.
        let y = 0.5 * (PLATE[2] + joint.height) + 0.0005;
        let mut feed = Hold::new(V::Y * y, Q::IDENTITY, V::Y * 3e4, [0.; 2]);
        feed.damps = 0.003;
        all.link(spindle, plate, Law::Hold(feed));
        let jaws = Jaws {
            at: V::ZERO,
            wide: joint.flats + 0.0002,
            tall: [-HALF, HALF],
            open: None,
        };
        let grip = Hex::new(
            jaws,
            nut.outline.clone(),
            joint.flats,
            joint.height,
            joint.nut,
        );
        all.link(bolt.nut, spindle, Law::Hex(grip));
        let motor = all.link(spindle, base, Law::Turn(Turn::new(0., 0.)));
        // Contacts exist from the first step. Both ends of the nut and the
        // outer lip of the plate can land on their respective supports.
        let mut support = |part, depth: f64, radius: f64, half: f64, count: i32| {
            let rim = (0..count).flat_map(|i| {
                let (s, c) = (TAU * f64::from(i) / f64::from(count)).sin_cos();
                [-half, half].map(|y| V::new(radius * s, y, radius * c))
            });
            all.link(
                part,
                base,
                Law::Face(Face {
                    at: V::Y * depth,
                    up: -V::Y,
                    radius: 0.,
                    cone: (1., 0.),
                    pile: Pile::new(rim, 1e6, 0.3),
                    tall: [f64::NEG_INFINITY, f64::INFINITY],
                    rub: 0.3,
                    shank: None,
                }),
            );
        };
        support(plate, TRAY, PLATE[1] - 0.0004, 0.5 * PLATE[2], 16);
        support(
            bolt.nut,
            FLOOR,
            joint.flats / 3_f64.sqrt(),
            0.5 * joint.height,
            6,
        );

        let mut socket = Shape::default();
        let blue = mesh::look([0.035, 0.17, 0.26], 0.35, 0.65);
        socket.socket(jaws.wide, OUTER, jaws.tall, 0.0005, blue);
        // Witness mark on the driving ring makes a stalled wrench legible.
        socket.block(
            V::Z * OUTER,
            V::new(0.0014, HALF - 0.0005, 0.00035),
            0.00015,
            mesh::look([0.99, 0.6, 0.08], 0.35, 0.25),
        );
        let mut tray = Shape::default();
        let rail = mesh::look([0.10, 0.12, 0.14], 0.4, 0.85);
        tray.lathe(
            &[
                (0.025, TRAY),
                (0.054, TRAY),
                (0.054, TRAY + 0.004),
                (0.025, TRAY + 0.004),
                (0.025, TRAY),
            ],
            64,
            rail,
        );
        let half = 0.5 * (FLOOR - TRAY - 0.004);
        for x in [-0.045, 0.045] {
            tray.block(
                V::new(x, FLOOR - half, 0.),
                V::new(0.004, half, 0.006),
                0.0006,
                rail,
            );
        }
        Self {
            spindle,
            motor,
            socket: skin(&socket, LARGER),
            tray: skin(&tray, LARGER),
        }
    }

    pub fn command(&self, rig: &mut Assembly, speed: f64, limit: f64) {
        let Law::Turn(drive) = &mut rig.all.links[self.motor].law else {
            unreachable!()
        };
        drive.speed = speed;
        drive.most = limit;
    }

    pub fn torque(&self, rig: &Assembly) -> f64 {
        let Law::Turn(drive) = &rig.all.links[self.motor].law else {
            unreachable!()
        };
        drive.gives
    }
}
