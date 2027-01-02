//! A bolted joint from a few numbers: size, grip, class of steel, friction.
use crate::bolts::cluster::Cluster;
use crate::bolts::contact::Pile;
use crate::bolts::law::{Engaged, Face, Law, Metal, Shank};
use crate::bolts::part::{Mass, Part};
use crate::bolts::thread::{FLANK, Size, nut_body, nut_points};
use glam::{DQuat as Q, DVec3 as V};
use std::f64::consts::{PI, TAU};

pub const STEEL: f64 = 2.06e11;
pub const SHEAR: f64 = 7.9e10;
/// What a plate is made of. It stays elastic.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Stuff {
    /// Young's modulus, Pa, and density, kg/m^3.
    pub young: f64,
    pub density: f64,
}
impl Stuff {
    pub const STEEL: Self = Self {
        young: STEEL,
        density: 7850.,
    };
    /// Wrought alloys, 69 to 73 GPa (EN 1999-1-1 gives 70).
    pub const ALUMINIUM: Self = Self {
        young: 7e10,
        density: 2700.,
    };
    /// Shear modulus, with the same Poisson's ratio as steel.
    pub fn shear(&self) -> f64 {
        self.young / STEEL * SHEAR
    }
}
/// Stiffness of a pair of teeth along the bolt for each metre of helix, N/m^2.
/// From the moment that one pitch of an M16 thread puts against tilting,
/// 6.7e4 N m/rad (Yokoyama, Izumi and Sakai 2010), as half of it times the
/// radius squared.
pub const TEETH: f64 = 5.4e10;
/// Fitted to the proof load of an M10 nut of class 8.
const STRIP: f64 = 0.84;
/// Stations of contact points per turn of thread.
pub const STATIONS: f64 = 6.18;

#[derive(Clone, Copy, Debug)]
pub struct Joint {
    pub size: Size,
    /// Height of the nut, width across its flats, and of the hole below it.
    pub height: f64,
    pub flats: f64,
    pub hole: f64,
    /// Thickness of what is clamped, and how much thread stands in it.
    pub grip: f64,
    pub free: f64,
    /// What is clamped.
    pub parts: Stuff,
    /// Yield and breaking stress of the bolt, Pa.
    pub steel: [f64; 2],
    /// Breaking stress of the nut, Pa.
    pub nut: f64,
    /// Friction in the thread and under the nut.
    pub rub: [f64; 2],
    /// Whole angle of the seat, rad. A flat one has half a turn, wheel nuts
    /// have a sixth.
    pub cone: f64,
}
impl Joint {
    pub fn new(size: Size, grip: f64) -> Self {
        let d = size.d;
        Self {
            size,
            height: 0.87 * d,
            flats: 1.5 * d,
            hole: 1.1 * d,
            grip,
            free: 0.4 * grip,
            parts: Stuff::STEEL,
            steel: [640e6, 800e6],
            nut: 640e6,
            rub: [0.12; 2],
            cone: PI,
        }
    }
    /// Section that bears tension, ISO 898-1.
    pub fn area(&self) -> f64 {
        let t = self.size.d - 0.938_194 * self.size.pitch;
        PI / 4. * t * t
    }
    /// Force that shears the teeth off the nut: its shear section by VDI 2230
    /// at 0.6 of the breaking stress. The factor is fitted to one nut, M10.
    pub fn strip(&self) -> f64 {
        let (Size { d, pitch: p, .. }, t) = (self.size, self.size.cut());
        // The countersinks take half of their depth off each end.
        let full = self.height - (0.52 * d - t.nut_edge) / 3f64.sqrt();
        let section = PI * d * full / p * (0.5 * p + (d - 2. * t.nut_middle) * FLANK);
        STRIP * 0.6 * self.nut * section
    }
    /// Mean radius of the ring under the nut, and its width.
    pub fn ring(&self) -> [f64; 2] {
        let out = 0.93 * self.flats;
        [0.25 * (out + self.hole), 0.5 * (out - self.hole)]
    }
    /// Sine and cosine of the angle between the axis and the seat.
    pub fn slant(&self) -> (f64, f64) {
        if self.cone >= PI {
            (1., 0.)
        } else {
            (0.5 * self.cone).sin_cos()
        }
    }
    /// The plates below the nut, by the fit for steel: Wileman, Choudhury and Green 1991.
    pub fn plates(&self) -> f64 {
        self.parts.young * self.size.d * 0.787_15 * (0.628_73 * self.size.d / self.grip).exp()
    }
    /// The bolt from its head to the face under the nut.
    pub fn shank(&self) -> Shank {
        let d = self.size.d;
        let thin = 2. * (self.area() / PI).sqrt();
        // The core inside the nut stretches and twists as half a diameter does,
        // and does not bend. Then sections down to the head.
        let core = 2. * self.size.cut().core;
        let section = |d: f64, l: f64| {
            [
                l / (STEEL * PI / 4. * d * d),
                l / (SHEAR * PI / 32. * d.powi(4)),
            ]
        };
        let mut soft = [section(core, 0.5 * d), section(d, 0.5 * d)];
        // Deflection and slope at the face from a force and a moment there. The
        // head tilts by 33 / (E d^3) a N m (Nishimura 2013, M10 to M22).
        let tilt = 33. / (STEEL * d.powi(3));
        let mut bend = [tilt * self.grip * self.grip, tilt * self.grip, tilt];
        let mut from = 0.;
        for (d, length) in [(thin, self.free), (d, self.grip - self.free)] {
            let more = section(d, length);
            soft[0] = [soft[0][0] + more[0], soft[0][1] + more[1]];
            let (stiff, to) = (STEEL * PI / 64. * d.powi(4), from + length);
            for (k, b) in bend.iter_mut().enumerate() {
                let n = 3 - k as i32;
                *b += (f64::powi(to, n) - f64::powi(from, n)) / (f64::from(n) * stiff);
            }
            from = to;
        }
        let [long, twist] = [soft[0][0] + soft[1][0], soft[0][1] + soft[1][1]];
        let whole = bend[0] * bend[2] - bend[1] * bend[1];
        let [push, both, turn] = [bend[2] / whole, -bend[1] / whole, bend[0] / whole];
        let mut stiff = [[0.; 6]; 6];
        stiff[1][1] = 1. / long;
        stiff[4][4] = 1. / twist;
        for (x, turning, sign) in [(0, 5, -1.), (2, 3, 1.)] {
            stiff[x][x] = push;
            stiff[turning][turning] = turn;
            stiff[x][turning] = sign * both;
            stiff[turning][x] = sign * both;
        }
        let metal = Metal {
            area: self.area(),
            length: self.free + 0.5 * d,
            yields: self.steel[0],
            breaks: self.steel[1],
            strain: 0.,
            limit: 0.12,
        };
        Shank::new(stiff, Some(metal))
    }
    /// The nut's teeth, for the thread of a bolt.
    pub fn engaged(&self) -> Engaged {
        let thread = self.size.cut();
        let points = nut_points(&thread, self.height, STATIONS);
        let along =
            self.height / thread.lead.abs() * f64::from(thread.starts) * TAU * thread.middle;
        // One flank of the two carries the load. A flank leans by 30 degrees,
        // so its own stiffness is more than what the bolt feels along its axis.
        let bearing = 0.5 * points.len() as f64;
        let stiff = TEETH / (1. - 0.25) * along / bearing;
        let mut out = Engaged::new(thread, points, stiff, self.rub[0]);
        out.strip = self.strip() / bearing;
        out
    }
    /// The ring under the nut on a seat whose hole has its middle at `at` and
    /// opens along Y.
    pub fn seat(&self, at: V) -> Face {
        let [radius, width] = self.ring();
        let (sin, cos) = self.slant();
        let ring = (0..8).flat_map(|i| {
            let (s, c) = (f64::from(i) * PI / 4.).sin_cos();
            [-0.29, 0.29].map(|side| {
                let r = radius + side * width;
                let up = (r - radius) * cos / sin;
                V::new(r * s, up - 0.5 * self.height, r * c)
            })
        });
        // As stiff along the bolt as the parts, whatever the slant.
        let mut pile = Pile::new(ring, 0., self.rub[1]);
        pile.stiff = self.plates() / (sin * sin) / pile.points.len() as f64;
        Face {
            at,
            up: V::Y,
            radius,
            cone: (sin, cos),
            pile,
            tall: [f64::NEG_INFINITY, f64::INFINITY],
            rub: self.rub[1],
            shank: None,
        }
    }
    /// Mass and moments of inertia of the nut.
    pub fn nut_mass(&self) -> Mass {
        let (mass, [along, across]) = nut_body(&self.size.cut(), self.height, self.flats);
        Mass::Own(mass, V::new(across, along, across))
    }
    /// Contacts lie between the edge of the nut and the crest of the bolt.
    pub fn thread_radius(&self) -> f64 {
        let t = self.size.cut();
        0.5 * (t.nut_edge + t.crest - 0.2 * (t.crest - t.nut_edge))
    }
    /// Torque per tension in the thread when the nut climbs, with `way` 1, or
    /// goes back, with -1.
    fn thread_arm(&self, way: f64) -> f64 {
        let r = self.thread_radius();
        let climb = way * self.size.cut().lead.abs() / (TAU * r);
        // Balance along and across the slope of a flank whose normal is tilted.
        let grip =
            self.rub[0] * (1. + climb * climb + FLANK * FLANK).sqrt() / (1. + climb * climb).sqrt();
        r * (climb + grip) / (1. - grip * climb)
    }
    /// Torque per tension that the seat takes.
    pub fn seat_arm(&self) -> f64 {
        self.rub[1] * self.ring()[0] / self.slant().0
    }
    /// Torque per tension: along the thread, lost in the thread, lost under
    /// the nut.
    pub fn arms(&self) -> [f64; 3] {
        let climb = self.size.cut().lead.abs() / TAU;
        [climb, self.thread_arm(1.) - climb, self.seat_arm()]
    }
    /// Torque per tension that moves the nut back.
    pub fn undoes(&self) -> f64 {
        self.thread_arm(-1.) + self.seat_arm()
    }
}

/// The places of one bolt in a cluster.
#[derive(Clone, Copy, Debug)]
pub struct Bolt {
    pub nut: usize,
    /// The threaded end of the bolt.
    pub tip: usize,
    pub shank: usize,
    pub thread: usize,
    pub seat: usize,
    pub turn: usize,
}
impl Cluster {
    /// A bolt whose head lies in `base` and whose nut presses on `plate`. The
    /// hole in the plate has its middle at `hole`, in the axes of the plate,
    /// and both bodies have their Y along the bolt. The nut lies `above` the
    /// plate, in the middle of its play, and nobody turns it.
    pub fn bolt(&mut self, joint: &Joint, base: usize, plate: usize, hole: V, above: f64) -> Bolt {
        let face = self.parts[plate].place(hole);
        let turn = self.parts[base].turn;
        // The part of the bolt inside the nut.
        let end = Part::new(face, turn, Mass::Own(0.05, V::splat(1e-6)));
        let y = 0.5 * joint.height + above;
        let thread = joint.engaged();
        let own = Q::from_rotation_y(TAU * y / thread.thread.lead);
        let nut = Part::new(face + turn * (V::Y * y), turn * own, joint.nut_mass());
        let mut shank = joint.shank();
        shank.end = self.parts[base].own(face);
        let (nut, tip) = (self.add(nut), self.add(end));
        let shank = self.link(tip, base, Law::Shank(shank));
        let mut seat = joint.seat(hole);
        seat.shank = Some(shank);
        let bolt = Bolt {
            nut,
            tip,
            shank,
            thread: self.link(nut, tip, Law::Thread(thread)),
            seat: self.link(nut, plate, Law::Face(seat)),
            turn: self.link(nut, base, Law::Turn(crate::bolts::law::Turn::new(0., 0.))),
        };
        self.links[bolt.turn].off = true;
        bolt
    }
    /// Somebody turns the nut at this speed, rad/s, with no more than this
    /// torque, or lets go.
    pub fn turn(&mut self, b: &Bolt, how: Option<(f64, f64)>) {
        let link = &mut self.links[b.turn];
        link.off = how.is_none();
        if let (Law::Turn(t), Some((speed, most))) = (&mut link.law, how) {
            (t.speed, t.most) = (speed, most);
        }
    }
    pub fn shank(&self, b: &Bolt) -> &Shank {
        match &self.links[b.shank].law {
            Law::Shank(s) => s,
            _ => unreachable!("a bolt keeps its shank there"),
        }
    }
    pub fn shank_mut(&mut self, b: &Bolt) -> &mut Shank {
        match &mut self.links[b.shank].law {
            Law::Shank(s) => s,
            _ => unreachable!("a bolt keeps its shank there"),
        }
    }
    pub fn thread_mut(&mut self, b: &Bolt) -> &mut Engaged {
        match &mut self.links[b.thread].law {
            Law::Thread(t) => t,
            _ => unreachable!("a bolt keeps its thread there"),
        }
    }
    pub fn thread(&self, b: &Bolt) -> &Engaged {
        match &self.links[b.thread].law {
            Law::Thread(t) => t,
            _ => unreachable!("a bolt keeps its thread there"),
        }
    }
    pub fn seat(&self, b: &Bolt) -> &Face {
        match &self.links[b.seat].law {
            Law::Face(f) => f,
            _ => unreachable!("a bolt keeps its seat there"),
        }
    }
    pub fn seat_mut(&mut self, b: &Bolt) -> &mut Face {
        match &mut self.links[b.seat].law {
            Law::Face(f) => f,
            _ => unreachable!("a bolt keeps its seat there"),
        }
    }
    /// Torque that the contacts put on the nut about its axis.
    pub fn held_back(&self, b: &Bolt) -> f64 {
        let nut = &self.parts[b.nut];
        let axis = nut.turn * V::Y;
        [b.thread, b.seat]
            .iter()
            .map(|l| {
                let force = &self.links[*l].force;
                let (f, m) = (
                    crate::bolts::part::first(force),
                    crate::bolts::part::last(force),
                );
                axis.dot(m - nut.at.cross(f))
            })
            .sum()
    }
    /// Angle of the nut about the bolt, within half a turn of zero.
    pub fn angle(&self, b: &Bolt) -> f64 {
        let x = self.parts[b.tip].turn.conjugate() * (self.parts[b.nut].turn * V::Z);
        x.x.atan2(x.z)
    }
    /// How far the nut leans from the bolt.
    pub fn tilt(&self, b: &Bolt) -> f64 {
        (self.parts[b.nut].turn * V::Y).angle_between(self.parts[b.tip].turn * V::Y)
    }
}
