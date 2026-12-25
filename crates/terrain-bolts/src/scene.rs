//! What the two benches are made of: a wheel on a hub, and two flanges with a
//! gasket. Their numbers, their shapes, and what an engine for bodies gets.
use crate::assembly::{Assembly, Flange, Hub};
use crate::bed::Sheet;
use crate::flex::Ring;
use crate::hex::Hex;
use crate::joint::{Joint, Stuff};
use crate::mesh::{CHROME, DARK, Look, STEEL, Shape, ZINC, look};
use crate::thread::m;
use crate::tool::{Driver, Spanner, Tool};
use glam::{DQuat as Q, DVec3 as V};
use std::f64::consts::{PI, TAU};
use terrain_bodies::{Part, Shape as Form, Solid};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Exhibit {
    /// A wheel of the pickup on a level axle, five cone nuts.
    Wheel,
    /// Two flanges of a 4 inch pipe, eight bolts and a gasket.
    Flange,
}
/// Everything that can be drawn, by its place in [`shapes`].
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
    Tool(u8),
}
const EACH: usize = 13;
impl Thing {
    fn order(self) -> usize {
        match self {
            Self::Stand => 0,
            Self::Plate => 1,
            Self::Gasket => 2,
            Self::Bolt => 3,
            Self::Stump => 4,
            Self::Nut(k) => 5 + usize::from(k.min(2)),
            Self::Torn => 8,
            Self::Tool(k) => 9 + usize::from(k.min(3)),
        }
    }
    /// Place in [`shapes`].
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
            joint: Joint::new(m(16., 2.), 0.051),
            bolts: 8,
            circle: 0.095_25,
            gasket: [0.0575, 0.0786],
            sheet: Sheet::FIBRE,
            stands: 0.026,
        }
    }
    pub fn build(self) -> Assembly {
        let mut all = match self {
            Self::Wheel => Assembly::wheel(&Self::wheel()),
            Self::Flange => Assembly::flange(&Self::flange()),
        };
        let nut = &mut all.nuts[Self::WORN];
        Hex::round_off(&mut nut.outline, nut.joint.flats, 0.9);
        all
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
    fn top(self) -> f64 {
        match self {
            Self::Wheel => Self::wheel().joint.grip - Self::wheel().out,
            Self::Flange => 0.5 * Self::flange().ring.thick,
        }
    }
    /// How long a bolt is from the face of the base to its end.
    fn long(self) -> f64 {
        match self {
            Self::Wheel => Self::wheel().joint.grip + Self::wheel().stands,
            Self::Flange => Self::flange().sheet.thick + 0.024 + Self::flange().stands,
        }
    }
    /// The angle at which a spanner starts its stroke, from +Z to +X.
    pub fn stroke(self) -> f64 {
        match self {
            Self::Wheel => 0.75 * PI,
            Self::Flange => 0.6 * PI,
        }
    }
    /// What lies in the box. A long one takes both hands.
    pub fn tools(self) -> [Held; 4] {
        let flats = self.joint().flats;
        let reach = if self == Self::Wheel { 0.35 } else { 0.5 };
        [
            ("Fingers", Tool::Fingers),
            ("Open spanner", Tool::Spanner(Spanner::new(flats, true))),
            (
                "Long ring spanner",
                Tool::Spanner(Spanner::new(flats, false).long(reach)),
            ),
            ("Impact driver", Tool::Driver(self.driver())),
        ]
    }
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
    /// middle at this place of the base, and that many nuts. It has their
    /// weight, so the assembly only gives it what goes beyond.
    pub fn stand(self, plate: Option<V>, nuts: usize) -> Solid {
        let steel = |half: [f64; 3], at: [f64; 3]| Part::new(Form::cuboid(half), 7850.).at(at);
        let (seat, turn) = self.seat();
        let flange = Self::flange();
        let mut solid = match self {
            Self::Wheel => Solid::of([
                steel([0.42, 0.02, 0.36], [0., 0.02, 0.]),
                steel([0.05, 0.3, 0.05], [0., 0.32, 0.]),
            ]),
            Self::Flange => Solid::of([
                steel([0.32, 0.02, 0.32], [0., 0.02, 0.]),
                Part::new(
                    Form::Cylinder {
                        radius: 0.057,
                        half: 0.36,
                    },
                    2200.,
                )
                .at([0., 0.4, 0.]),
                // The lower flange with the gasket on it.
                Part::new(
                    Form::Cylinder {
                        radius: self.rim(),
                        half: 0.5 * (flange.ring.thick + flange.sheet.thick),
                    },
                    7850.,
                )
                .at((seat - V::Y * 0.5 * (flange.ring.thick - flange.sheet.thick)).to_array()),
            ]),
        };
        let all = self.build();
        let mass = |i: usize| all.all.parts[i].weight();
        if let Some(plate) = plate {
            let at = seat + turn * plate;
            solid = solid.with(
                self.plate(mass(all.plate))
                    .at(at.to_array())
                    .turned(turn.to_array()),
            );
        }
        if nuts > 0 {
            let weight = mass(all.nuts[0].bolt.nut) * nuts as f64;
            let radius = 0.01;
            let density = weight / (4. / 3. * PI * radius * radius * radius);
            let at = seat + turn * V::Y * 0.5 * self.long();
            let form = Form::Ball { radius };
            solid = solid.with(Part::new(form, density).at(at.to_array()).ballast());
        }
        solid
    }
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

const PAINT: Look = look([0.035, 0.105, 0.135], 0.5, 0.);
const CAST: Look = look([0.10, 0.10, 0.11], 0.65, 0.4);
const RUBBER: Look = look([0.018, 0.018, 0.019], 0.92, 0.);
const RIM: Look = look([0.50, 0.51, 0.52], 0.32, 1.);
const SHEET: Look = look([0.03, 0.14, 0.09], 0.8, 0.);
const GRIP: Look = look([0.50, 0.12, 0.01], 0.55, 0.);

/// All that the benches need, in the order of [`Thing::shape`].
pub fn shapes() -> Vec<Shape> {
    [Exhibit::Wheel, Exhibit::Flange]
        .into_iter()
        .flat_map(|kind| {
            let joint = kind.joint();
            let nut = |worn: f64| {
                let mut shape = Shape::default();
                shape.nut(&joint, worn, ZINC);
                shape
            };
            let bolt = |long: f64| {
                let mut shape = Shape::default();
                shape.thread(joint.size, long, STEEL);
                shape
            };
            let mut torn = nut(0.3);
            let short = joint.height + 0.6 * joint.grip;
            torn.add(
                &bolt(short),
                V::Y * (-0.5 * joint.height - 0.3 * joint.grip),
                Q::IDENTITY,
            );
            let [_, open, ring, driver] = kind.tools();
            let mut out = vec![Shape::default(); EACH];
            for (thing, shape) in [
                (Thing::Stand, stand(kind)),
                (Thing::Plate, plate(kind)),
                (Thing::Gasket, gasket(kind)),
                (Thing::Bolt, bolt(kind.long())),
                (Thing::Stump, bolt(0.35 * joint.grip + 0.004)),
                (Thing::Nut(0), nut(0.)),
                (Thing::Nut(1), nut(0.55)),
                (Thing::Nut(2), nut(0.95)),
                (Thing::Torn, torn),
                (Thing::Tool(1), tool(kind, open.1)),
                (Thing::Tool(2), tool(kind, ring.1)),
                (Thing::Tool(3), tool(kind, driver.1)),
            ] {
                out[thing.order()] = shape;
            }
            out
        })
        .collect()
}

fn stand(kind: Exhibit) -> Shape {
    let mut s = Shape::default();
    let (seat, turn) = kind.seat();
    match kind {
        Exhibit::Wheel => {
            s.block(V::new(0., 0.02, 0.), V::new(0.42, 0.02, 0.36), 0.004, PAINT);
            s.block(V::new(0., 0.33, 0.), V::new(0.05, 0.31, 0.05), 0.006, PAINT);
            for side in [-1., 1.] {
                // Braces from the foot to the post.
                s.rod(
                    V::new(side * 0.34, 0.04, 0.),
                    V::new(side * 0.04, 0.46, 0.),
                    0.018,
                    PAINT,
                );
                for z in [-1., 1.] {
                    s.rod(
                        V::new(side * 0.37, 0.03, z * 0.31),
                        V::new(side * 0.37, 0.052, z * 0.31),
                        0.014,
                        ZINC,
                    );
                }
            }
            let mut hub = Shape::default();
            let w = Exhibit::wheel();
            let [inner, outer] = w.face;
            hub.lathe(
                &[
                    (0., -0.19),
                    (0.04, -0.19),
                    (0.044, -0.186),
                    (0.044, -0.05),
                    (0.052, -0.04),
                    (0.052, -0.014),
                    (outer - 0.001, -0.014),
                    (outer, -0.013),
                    (outer, -0.001),
                    (outer - 0.001, 0.),
                    (inner, 0.),
                    (inner, w.spigot - 0.002),
                    (inner - 0.002, w.spigot),
                    (0.021, w.spigot),
                    (0.021, w.spigot + 0.012),
                    (0.018, w.spigot + 0.015),
                    (0., w.spigot + 0.015),
                ],
                64,
                CAST,
            );
            s.add(&hub, seat, turn);
        }
        Exhibit::Flange => {
            s.block(V::new(0., 0.02, 0.), V::new(0.32, 0.02, 0.32), 0.004, PAINT);
            for i in 0..4 {
                let turn = Q::from_rotation_y(f64::from(i) * PI / 2.);
                s.rod(
                    turn * V::new(0.27, 0.04, 0.),
                    turn * V::new(0.05, 0.36, 0.),
                    0.014,
                    PAINT,
                );
            }
            let mut pipe = half(PAINT);
            pipe.lathe(&[(0.0571, 0.04 - seat.y), (0.0571, -0.06)], 48, PAINT);
            s.add(&pipe, seat, turn);
        }
    }
    s
}
/// The lower flange with its neck, the sealing face at zero.
fn half(paint: Look) -> Shape {
    let f = Exhibit::flange();
    let (
        Ring {
            inner,
            outer,
            thick,
            ..
        },
        hole,
    ) = (f.ring, 0.5 * f.joint.hole);
    let mut s = Shape::default();
    s.lathe(
        &[(0.0571, -0.062), (0.066, -thick - 0.004), (0.069, -thick)],
        48,
        paint,
    );
    s.lathe(
        &[
            (outer - 0.0015, -thick),
            (outer, 0.0015 - thick),
            (outer, -0.0015),
            (outer - 0.0015, 0.),
        ],
        64,
        STEEL,
    );
    s.lathe(&[(inner - 0.0065, 0.), (inner - 0.0065, -0.12)], 48, DARK);
    let mut up = Shape::default();
    up.sieve(
        [inner - 0.0065, outer - 0.0015],
        (f.bolts, f.circle, hole),
        0.,
        STEEL,
    );
    s.add(&up, V::ZERO, Q::IDENTITY);
    let mut down = Shape::default();
    down.sieve(
        [0.069, outer - 0.0015],
        (f.bolts, f.circle, hole),
        thick,
        STEEL,
    );
    s.add(&down, V::ZERO, Q::from_rotation_x(PI));
    s.bores(f.bolts, f.circle, [(hole, 0.), (hole, -thick)], DARK);
    // The heads of the bolts lie below.
    let mut head = Shape::default();
    head.nut(&f.joint, 0., ZINC);
    for i in 0..f.bolts {
        let at = Q::from_rotation_y(TAU * i as f64 / f.bolts as f64) * V::Z * f.circle;
        s.add(
            &head,
            at - V::Y * (thick + 0.5 * f.joint.height),
            Q::IDENTITY,
        );
    }
    s
}
fn plate(kind: Exhibit) -> Shape {
    let mut s = Shape::default();
    let top = kind.top();
    match kind {
        Exhibit::Wheel => {
            let w = Exhibit::wheel();
            let (bore, hole) = (w.face[0] + w.play, 0.5 * w.joint.hole);
            let (disc, back) = (top, top - w.joint.grip);
            // Tyre and rim, around the middle of the wheel.
            let round = |r: f64, y: f64, a: f64, b: f64, turn: f64| {
                (r + a * turn.sin(), y + b * turn.cos())
            };
            let mut tyre = vec![(0.196, -0.094), (0.215, -0.108), (0.262, -0.111)];
            tyre.extend(
                (0..=6).map(|i| round(0.292, -0.074, 0.035, 0.034, PI - f64::from(i) * PI / 12.)),
            );
            for k in 0..4 {
                // Grooves round the tread.
                let y = -0.045 + 0.03 * f64::from(k);
                tyre.extend([
                    (0.33, y - 0.004),
                    (0.321, y - 0.003),
                    (0.321, y + 0.003),
                    (0.33, y + 0.004),
                ]);
            }
            tyre.extend((0..=6).map(|i| {
                round(
                    0.292,
                    0.074,
                    0.035,
                    0.034,
                    0.5 * PI - f64::from(i) * PI / 12.,
                )
            }));
            tyre.extend([(0.262, 0.111), (0.215, 0.108), (0.196, 0.094)]);
            s.lathe(&tyre, 96, RUBBER);
            s.lathe(
                &[
                    (0.196, 0.094),
                    (0.205, 0.1),
                    (0.203, 0.104),
                    (0.192, 0.099),
                    (0.186, 0.08),
                    (0.163, 0.066),
                    (0.163, -0.02),
                    (0.150, disc + 0.002),
                    (0.118, disc + 0.016),
                    (0.094, disc + 0.012),
                    (0.085, disc),
                ],
                96,
                RIM,
            );
            s.lathe(
                &[
                    (0.085, back),
                    (0.096, back + 0.006),
                    (0.118, disc + 0.010),
                    (0.150, back + 0.004),
                    (0.170, -0.03),
                    (0.170, 0.05),
                    (0.196, 0.094),
                ],
                96,
                CAST,
            );
            s.lathe(&[(0.170, -0.03), (0.190, -0.08), (0.196, -0.094)], 96, CAST);
            // The disc with cone seats.
            let seat = hole + 0.0032;
            s.sieve([bore, 0.085], (w.bolts, w.circle, seat), disc, RIM);
            s.bores(
                w.bolts,
                w.circle,
                [(seat, disc), (hole, disc - 0.0032 * 3f64.sqrt())],
                STEEL,
            );
            s.bores(
                w.bolts,
                w.circle,
                [(hole, disc - 0.0032 * 3f64.sqrt()), (hole, back)],
                DARK,
            );
            s.lathe(&[(bore, disc), (bore, back)], 64, STEEL);
            let mut behind = Shape::default();
            behind.sieve([bore, 0.085], (w.bolts, w.circle, hole), -back, CAST);
            // Turned over about the first hole, so that the holes stay.
            s.add(&behind, V::ZERO, Q::from_rotation_z(PI));
        }
        Exhibit::Flange => {
            // The lower one turned over, with its face down and a short pipe.
            let f = Exhibit::flange();
            let (
                Ring {
                    inner,
                    outer,
                    thick,
                    ..
                },
                hole,
            ) = (f.ring, 0.5 * f.joint.hole);
            let low = -0.5 * thick;
            s.lathe(
                &[
                    (outer - 0.0015, low),
                    (outer, low + 0.0015),
                    (outer, top - 0.0015),
                    (outer - 0.0015, top),
                ],
                64,
                STEEL,
            );
            s.sieve(
                [0.069, outer - 0.0015],
                (f.bolts, f.circle, hole),
                top,
                STEEL,
            );
            let mut down = Shape::default();
            down.sieve(
                [inner - 0.0065, outer - 0.0015],
                (f.bolts, f.circle, hole),
                -low,
                STEEL,
            );
            s.add(&down, V::ZERO, Q::from_rotation_z(PI));
            s.bores(f.bolts, f.circle, [(hole, top), (hole, low)], DARK);
            s.lathe(
                &[
                    (0.069, top),
                    (0.066, top + 0.004),
                    (0.0571, top + 0.04),
                    (0.0571, top + 0.13),
                    (0.051, top + 0.13),
                ],
                48,
                PAINT,
            );
            s.lathe(&[(0.051, top + 0.13), (0.051, low)], 48, DARK);
        }
    }
    s
}
fn gasket(kind: Exhibit) -> Shape {
    let mut s = Shape::default();
    if kind == Exhibit::Flange {
        let f = Exhibit::flange();
        let ([inner, outer], thick) = (f.gasket, f.sheet.thick);
        s.lathe(
            &[
                (inner, 0.),
                (outer, 0.),
                (outer, thick),
                (inner, thick),
                (inner, 0.),
            ],
            64,
            SHEET,
        );
    }
    s
}
/// In the axes of the body that [`Assembly::take`] makes of it.
fn tool(kind: Exhibit, tool: Tool) -> Shape {
    let mut s = Shape::default();
    match tool {
        Tool::Fingers => {}
        Tool::Spanner(t) => {
            let head = V::Z * -0.35 * t.length;
            let half = 0.5 * t.thick;
            // Over the rim, if there is one: the handle stands off.
            let deep = kind == Exhibit::Wheel;
            let lift = if deep { 0.11 } else { 0.03 };
            let end = head + V::Z * t.length * 1.06 + V::Y * lift;
            if t.open {
                let (wide, reach) = (0.5 * t.wide, 0.6 * t.wide);
                for side in [-1., 1.] {
                    let middle = head + V::new(side * (wide + 0.17 * t.wide), 0., 0.05 * t.wide);
                    s.block(
                        middle,
                        V::new(0.17 * t.wide, half, reach + 0.05 * t.wide),
                        0.0012,
                        CHROME,
                    );
                }
                s.block(
                    head + V::Z * 0.82 * t.wide,
                    V::new(0.84 * t.wide, half, 0.2 * t.wide),
                    0.0012,
                    CHROME,
                );
                let neck = head + V::Z * 0.95 * t.wide;
                s.rod(neck, neck + V::Y * lift, 0.35 * t.wide, CHROME);
                s.rod(neck + V::Y * lift, end, 0.24 * t.wide, CHROME);
            } else {
                let (wide, high) = (0.80 * t.wide, if deep { half + 0.03 } else { half });
                let mut ring = Shape::default();
                ring.socket(t.wide, wide, [-half, high], CHROME);
                if deep {
                    // A socket on a bent bar.
                    let rod = 0.42 * t.wide;
                    ring.lathe(
                        &[
                            (wide, high),
                            (wide, high + 0.004),
                            (rod, high + 0.012),
                            (0., high + 0.012),
                        ],
                        48,
                        CHROME,
                    );
                    ring.rod(V::Y * high, V::Y * (lift + rod), rod, CHROME);
                    s.rod(head + V::Y * lift, end, rod, CHROME);
                } else {
                    let side = head + V::Z * (wide - 0.1 * t.wide);
                    let knee = side + V::new(0., lift, 1.2 * t.wide);
                    s.rod(side, knee, 0.26 * t.wide, CHROME);
                    s.rod(knee, end, 0.26 * t.wide, CHROME);
                }
                s.add(&ring, head, Q::IDENTITY);
            }
        }
        Tool::Driver(d) => {
            let high = 0.5 * kind.joint().height;
            let long = if kind == Exhibit::Wheel { 0.13 } else { 0.05 };
            s.socket(d.wide, 0.72 * d.wide, [-high, high + 0.004], DARK);
            s.bar(0.72 * d.wide, high + 0.004, high + long, 0.001, 36, DARK);
            let up = high + long;
            let mut nose = Shape::default();
            nose.lathe(
                &[
                    (0., 0.),
                    (0.012, 0.),
                    (0.018, 0.012),
                    (0.030, 0.03),
                    (0.034, 0.07),
                    (0.034, 0.075),
                ],
                40,
                CAST,
            );
            nose.lathe(
                &[
                    (0.034, 0.075),
                    (0.036, 0.077),
                    (0.036, 0.15),
                    (0.031, 0.158),
                    (0., 0.160),
                ],
                40,
                GRIP,
            );
            s.add(&nose, V::Y * up, Q::IDENTITY);
            // The handle hangs off to +Z, the battery at its end.
            s.block(
                V::new(0., up + 0.125, 0.09),
                V::new(0.017, 0.022, 0.07),
                0.006,
                GRIP,
            );
            s.block(
                V::new(0., up + 0.115, 0.055),
                V::new(0.008, 0.032, 0.006),
                0.003,
                DARK,
            );
            s.block(
                V::new(0., up + 0.115, 0.185),
                V::new(0.036, 0.058, 0.03),
                0.006,
                DARK,
            );
        }
    }
    s
}
