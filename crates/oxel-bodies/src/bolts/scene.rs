//! What the two benches are made of: a wheel on a hub, and two flanges with a
//! gasket. Their numbers, and what an engine for bodies gets.
use crate::bolts::assembly::{Assembly, Flange, Hub, Lap};
use crate::bolts::bed::Sheet;
use crate::bolts::flex::Ring;
use crate::bolts::hex::Hex;
use crate::bolts::joint::{Joint, Stuff};
use crate::bolts::law::Post;
use crate::bolts::reach::Spot;
use crate::bolts::thread::m;
use crate::bolts::tool::{Driver, Spanner, Tool};
use crate::{Part, Shape as Form, Solid};
use glam::{DQuat as Q, DVec3 as V};
use std::f64::consts::{PI, TAU};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Exhibit {
    /// A wheel of the pickup on a level axle, five cone nuts.
    Wheel,
    /// Two flanges of a 4 inch pipe, eight bolts and a gasket.
    Flange,
}
/// Everything that can be drawn, by its place in [`crate::bolts::shapes()`].
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Thing {
    /// The part that stands on the ground, and the plate.
    Stand,
    Plate,
    /// Between them, if anything.
    Gasket,
    /// A bolt from its foot to its end, and what is left of a broken one.
    Bolt,
    Stump,
    /// New, worn and round.
    Nut(u8),
    /// A nut with the end of its bolt.
    Torn,
    /// Of the driver only the socket, which is what turns.
    Tool(u8),
    /// The lower flange, a ring with the bolts in it.
    Ring,
    /// The driver without its socket.
    Machine,
}
/// So many each bench has.
pub(crate) const EACH: usize = 15;
impl Thing {
    pub(crate) fn order(self) -> usize {
        match self {
            Self::Stand => 0,
            Self::Plate => 1,
            Self::Gasket => 2,
            Self::Bolt => 3,
            Self::Stump => 4,
            Self::Nut(k) => 5 + usize::from(k.min(2)),
            Self::Torn => 8,
            Self::Tool(k) => 9 + usize::from(k.min(3)),
            Self::Ring => 13,
            Self::Machine => 14,
        }
    }
    /// Place in [`crate::bolts::shapes()`].
    pub fn shape(self, kind: Exhibit) -> usize {
        self.order() + if kind == Exhibit::Wheel { 0 } else { EACH }
    }
}

/// A tool in the box: its name and what it is.
pub type Held = (&'static str, Tool);

impl Exhibit {
    pub fn wheel() -> Hub {
        Hub {
            joint: Joint {
                height: 0.0165,
                flats: 0.019,
                hole: 0.0135,
                cone: TAU / 6.,
                rub: [0.15; 2],
                grip: 0.012,
                free: 0.005,
                ..Joint::new(m(12., 1.5), 0.012)
            },
            bolts: 5,
            circle: 0.057_15,
            face: [0.032, 0.075],
            spigot: 0.009,
            play: 0.1e-3,
            wheel: 22.,
            inertia: [0.75, 1.2],
            out: 0.03,
            stands: 0.025,
        }
    }
    pub fn flange() -> Flange {
        Flange {
            ring: Ring {
                inner: 0.0575,
                outer: 0.1145,
                thick: 0.024,
                metal: Stuff::STEEL,
                hub: 2.6e6,
                pair: true,
            },
            // The nut of ISO 4032. It clamps two flanges, the lip and the gasket.
            joint: Joint {
                height: 0.0148,
                ..Joint::new(m(16., 2.), 0.057)
            },
            bolts: 8,
            circle: 0.095_25,
            gasket: [0.0575, 0.0786],
            sheet: Sheet::FIBRE,
            stands: 0.026,
        }
    }
    /// A lap joint of 4 inch, ASME B16.5 class 150 with a stub end of B16.9:
    /// the pipe ends in a lip, and the lower flange is a ring that slides on
    /// the pipe below it. The pipe carries the lip, the lip carries the upper
    /// flange, and only the bolts carry the ring.
    pub fn lap() -> Lap {
        let bore = 0.0584;
        // The braces of the stand stop it.
        let [(r0, y0), (r1, y1)] = Self::BRACE;
        let slope = (y1 - y0) / (r0 - r1);
        let inside = bore + 0.0015;
        let top = y1 - slope * (inside - r1) + Self::ROD * slope.hypot(1.);
        Lap {
            pipe: 0.057_15,
            bore,
            lip: 0.006,
            stop: (inside, top - Self::Flange.seat().0.y),
        }
    }
    /// Radius and height of both ends of the four braces that hold the pipe
    /// upright, along the axes X and Z, and how thick they are.
    pub(crate) const BRACE: [(f64, f64); 2] = [(0.30, 0.03), (0.05, 0.38)];
    pub(crate) const ROD: f64 = 0.014;
    pub fn build(self) -> Assembly {
        let mut all = match self {
            Self::Wheel => Assembly::wheel(&Self::wheel()),
            Self::Flange => Assembly::lapped(&Self::flange(), &Self::lap()),
        };
        all.posts = self.posts();
        let nut = &mut all.nuts[Self::WORN];
        // The nut of the flange is taller, so more of it has to be gone.
        let gone = if self == Self::Wheel { 0.9 } else { 0.91 };
        Hex::round_off(&mut nut.outline, nut.joint.flats, gone);
        nut.look();
        all
    }
    /// The same after it has come to rest on its stand under this gravity, m/s^2,
    /// so that a bench that nobody touches costs nothing from the start.
    pub fn ready(self, gravity: f64) -> Assembly {
        let mut all = self.build();
        let down = self.seat().1.conjugate() * (V::NEG_Y * gravity);
        all.all.gravity = down;
        // Two seconds are more than enough.
        let mut ticks = 0;
        while !all.is_asleep() && ticks < 120 {
            all.step(1. / 60.);
            ticks += 1;
        }
        all
    }
    /// Mass of the plate, of the lower flange with its bolts and of one nut, kg.
    pub fn weighs(self, all: &Assembly) -> [f64; 3] {
        [all.plate, all.foot, all.nuts[0].bolt.nut].map(|i| all.all.parts[i].weight())
    }
    /// Somebody has been at this nut with a bad tool. Two arms on an open
    /// spanner slip off it, and a ring still turns it.
    pub const WORN: usize = 2;
    pub fn joint(self) -> Joint {
        match self {
            Self::Wheel => Self::wheel().joint,
            Self::Flange => Self::flange().joint,
        }
    }
    /// Radius of the circle on which the bolts stand.
    pub fn circle(self) -> f64 {
        match self {
            Self::Wheel => Self::wheel().circle,
            Self::Flange => Self::flange().circle,
        }
    }
    pub fn bolts(self) -> usize {
        match self {
            Self::Wheel => 5,
            Self::Flange => 8,
        }
    }
    /// Where the base sits on the stand. Along the bolts is its Y.
    pub fn seat(self) -> (V, Q) {
        match self {
            // The axle looks along Z, and X of the assembly is up.
            Self::Wheel => (
                V::new(0., 0.62, 0.14),
                Q::from_mat3(&glam::DMat3::from_cols(V::Y, V::Z, V::X)),
            ),
            Self::Flange => (V::Y * 0.8, Q::IDENTITY),
        }
    }
    /// Height of the plate's outer face over its middle.
    pub(crate) fn top(self) -> f64 {
        match self {
            Self::Wheel => Self::wheel().joint.grip - Self::wheel().out,
            Self::Flange => 0.5 * Self::flange().ring.thick,
        }
    }
    /// How long a bolt is from the face of the base to its end.
    pub(crate) fn long(self) -> f64 {
        match self {
            Self::Wheel => Self::wheel().joint.grip + Self::wheel().stands,
            Self::Flange => Self::flange().joint.grip + Self::flange().stands,
        }
    }
    /// Angle of bolt `i` about the middle, from +Z to +X. A handle on its nut
    /// points this way: outwards, where nothing stands.
    pub fn angle(self, i: usize) -> f64 {
        TAU * i as f64 / self.bolts() as f64
    }
    /// Where the handle of the driver points at bolt `i`: outwards, or down
    /// when the hand comes from the side.
    pub(crate) fn hangs(self, i: usize) -> f64 {
        match self {
            Self::Wheel => -0.5 * PI,
            Self::Flange => self.angle(i),
        }
    }
    /// What lies in the box. A long one takes both hands. On the wheel the
    /// handles have to clear the tyre.
    pub fn tools(self) -> [Held; 4] {
        let flats = self.joint().flats;
        let (reach, open, ring) = match self {
            Self::Wheel => (0.35, 0.13, 0.13),
            Self::Flange => (0.5, 0., 0.03),
        };
        [
            ("Fingers", Tool::Fingers),
            (
                "Open spanner",
                Tool::Spanner(Spanner::new(flats, true).cranked(open)),
            ),
            (
                "Long ring spanner",
                Tool::Spanner(Spanner::new(flats, false).long(reach).cranked(ring)),
            ),
            ("Impact driver", Tool::Driver(self.driver())),
        ]
    }
    /// Where tool `k` lies when nobody has it: on the foot of the stand, or on
    /// a peg.
    pub fn rack(self, k: usize) -> Spot {
        let half = 0.5 * self.joint().height;
        let (x, z, high, way) = match (self, k) {
            // Seen from the base: -X is down, and +Z to the right.
            (Self::Wheel, 1) => (0.24 - 0.62, -Self::POST, -0.07, -0.5 * PI),
            (Self::Wheel, 2) => (0.46 - 0.62, Self::POST, -0.07, -0.5 * PI),
            (Self::Wheel, _) => (0.50 - 0.62, -Self::POST, -0.07, -0.5 * PI),
            (Self::Flange, 1) => (-0.10, 0.32, -0.7555, 0.5 * PI),
            (Self::Flange, 2) => (0.32, -0.25, -0.7525, 0.),
            (Self::Flange, _) => (-0.30, -0.2, half - 0.76, 0.5 * PI),
        };
        Spot::new(V::new(x, high, z), way)
    }
    /// Half of the way between the two posts with pegs beside the wheel. The
    /// longest handle reaches 0.42 m from the axle and has to go by.
    pub(crate) const POST: f64 = 0.46;
    /// From the nut to where a hand waits with tool `k`: outwards and up. And
    /// from the nut to where the tool goes on: along its handle, and up.
    pub fn waits(self, k: usize) -> [[f64; 2]; 2] {
        match (self, k) {
            (Self::Wheel, 1 | 2) => [[0.03, 0.12], [0., 0.034]],
            (Self::Wheel, _) => [[0.03, 0.12], [0., 0.04]],
            (Self::Flange, 1) => [[0.10, 0.], [0.036, 0.]],
            (Self::Flange, 2) => [[0.09, 0.05], [0., 0.031]],
            (Self::Flange, _) => [[0.09, 0.08], [0., 0.045]],
        }
    }
    /// Height of the face below the nuts.
    pub fn face(self) -> f64 {
        match self {
            Self::Wheel => Self::wheel().joint.grip,
            Self::Flange => Self::flange().sheet.thick + Self::flange().ring.thick,
        }
    }
    /// So far below the place where it waits a tool still goes straight up.
    pub(crate) fn drop(self) -> f64 {
        match self {
            // Out over the tyre first.
            Self::Wheel => 0.,
            Self::Flange => 0.45,
        }
    }
    /// What stands on the plate for good, in its axes.
    fn posts(self) -> Vec<Post> {
        let post = |high: f64, radius: f64, tall: f64| Post {
            top: V::Y * high,
            radius,
            tall,
        };
        let top = self.top();
        match self {
            // The cap of the axle.
            Self::Wheel => vec![post(top + 0.012, 0.021, 0.04)],
            Self::Flange => vec![
                post(top, self.rim(), 2. * top),
                post(top + Self::PIPE, Self::lap().pipe, Self::PIPE + top),
                post(top + 0.004, 0.066, 0.01),
            ],
        }
    }
    /// So far the pipe stands up from the upper flange.
    pub(crate) const PIPE: f64 = 0.13;
    /// Set so that it does not overdo it.
    pub fn driver(self) -> Driver {
        let flats = self.joint().flats;
        Driver::new(flats).at(if self == Self::Wheel {
            30.
        } else {
            2600. / 60.
        })
    }

    /// The stand with what is on it now: the plate, if it is there, with its
    /// middle at this place of the base, the ring so far below its lip, and that
    /// many nuts. It has their weight, so the assembly only gives it what goes
    /// beyond.
    pub fn stand(
        self,
        [slab, ring, nut]: [f64; 3],
        plate: Option<V>,
        sunk: f64,
        nuts: usize,
    ) -> Solid {
        let steel = |half: [f64; 3], at: [f64; 3]| Part::new(Form::cuboid(half), 7850.).at(at);
        let (seat, turn) = self.seat();
        let pipe = |low: f64, high: f64, radius: f64, density: f64| {
            let half = 0.5 * (high - low);
            let form = Form::Cylinder { radius, half };
            Part::new(form, density).at([0., low + half, 0.])
        };
        // A pipe is mostly air.
        const PIPE: f64 = 1700.;
        let mut solid = match self {
            Self::Wheel => Solid::of([
                steel([Self::WIDE, 0.02, Self::FOOT], [0., 0.02, 0.]),
                steel([0.05, 0.3, 0.05], [0., 0.32, 0.]),
            ]),
            Self::Flange => {
                let (f, lap) = (Self::flange(), Self::lap());
                let half = Self::FOOT;
                let mut solid = Solid::of([
                    steel([half, 0.02, half], [0., 0.02, 0.]),
                    pipe(0.04, seat.y - lap.lip, lap.pipe, PIPE),
                    // With the gasket, on which the upper flange lies.
                    pipe(seat.y - lap.lip, seat.y + f.sheet.thick, f.gasket[1], PIPE),
                ]);
                let [(r0, y0), (r1, y1)] = Self::BRACE;
                let long = (y1 - y0).hypot(r0 - r1);
                let form = Form::Cylinder {
                    radius: Self::ROD,
                    half: 0.5 * long,
                };
                for i in 0..4 {
                    let way = Q::from_rotation_y(f64::from(i) * 0.5 * PI);
                    let lean = Q::from_rotation_x(-((r0 - r1) / (y1 - y0)).atan());
                    let middle = way * V::new(0., 0.5 * (y0 + y1), 0.5 * (r0 + r1));
                    let rod = Part::new(form.clone(), 2500.).at(middle.to_array());
                    solid = solid.with(rod.turned((way * lean).to_array()));
                }
                // The ring, wherever it is.
                let (radius, half) = (f.ring.outer, 0.5 * f.ring.thick);
                let density = ring / (TAU * radius * radius * half);
                let at = seat - V::Y * (lap.lip + half + sunk);
                solid.with(Part::new(Form::Cylinder { radius, half }, density).at(at.to_array()))
            }
        };
        if let Some(plate) = plate {
            let at = seat + turn * plate;
            solid = solid.with(self.plate(slab).at(at.to_array()).turned(turn.to_array()));
            if self == Self::Flange {
                let low = at.y + self.top();
                solid = solid.with(pipe(low, low + Self::PIPE, Self::lap().pipe, 1.));
            }
        }
        if nuts > 0 {
            let weight = nut * nuts as f64;
            let radius = 0.01;
            let density = weight / (4. / 3. * PI * radius * radius * radius);
            let at = seat + turn * V::Y * 0.5 * self.long();
            let form = Form::Ball { radius };
            solid = solid.with(Part::new(form, density).at(at.to_array()).ballast());
        }
        solid
    }
    /// Half of the width of the plate below a stand, and of that below the wheel
    /// to the side.
    pub(crate) const FOOT: f64 = 0.36;
    pub(crate) const WIDE: f64 = 0.5;
    /// Radius of the plate, where hands can hold it.
    pub fn rim(self) -> f64 {
        match self {
            Self::Wheel => 0.33,
            Self::Flange => Self::flange().ring.outer,
        }
    }
    /// The plate as one drum around its middle.
    fn plate(self, mass: f64) -> Part {
        let half = match self {
            Self::Wheel => 0.1,
            Self::Flange => 0.5 * Self::flange().ring.thick,
        };
        let radius = self.rim();
        let density = mass / (TAU * radius * radius * half);
        Part::new(Form::Cylinder { radius, half }, density)
    }
    /// What came off, for the engine: the plate, or a nut.
    pub fn loose(self, plate: bool, mass: f64) -> Solid {
        if plate {
            let mut wheel = Solid::of([self.plate(mass)]);
            if self == Self::Flange {
                let form = Form::Cylinder {
                    radius: Self::lap().pipe,
                    half: 0.5 * Self::PIPE,
                };
                let at = [0., self.top() + 0.5 * Self::PIPE, 0.];
                wheel = wheel.with(Part::new(form, 1.).at(at));
            }
            // Rubber against steel floors and wood.
            (wheel.friction, wheel.bounce) = if self == Self::Wheel {
                (0.8, 0.45)
            } else {
                (0.4, 0.1)
            };
            return wheel;
        }
        let joint = self.joint();
        let (radius, half) = (0.55 * joint.flats, 0.5 * joint.height);
        let density = mass / (TAU * radius * radius * half);
        let corners = [-half, half].into_iter().flat_map(|y| {
            (0..6).map(move |i| {
                let (sin, cos) = (f64::from(i) * PI / 3.).sin_cos();
                [1.05 * radius * sin, y, 1.05 * radius * cos]
            })
        });
        let points = corners.collect();
        Solid::new(Form::Hull { points }, density)
            .weighing(mass)
            .rubbing(0.4)
            .bouncing(0.35)
    }
}
