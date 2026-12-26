//! What a ship is made of: a tree of parts, each with a shape, a mass and a
//! link that can bear so much. Metres from a point on the ground in the middle
//! below the ship as it stands. Y is up through the nose, Z forward, X left.
use glam::{DMat3, DQuat, DVec3};
use std::f64::consts::PI;

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Form {
    /// Half its edges.
    Box(DVec3),
    /// Around Y. The radii of its lower and upper end, and half its height.
    Round {
        below: f64,
        above: f64,
        half: f64,
    },
    /// A square roof with this half width, half height and half length. Its middle
    /// is that of its mass, a quarter of the way up.
    Roof(DVec3),
    Ball(f64),
}
impl Form {
    pub fn tube(radius: f64, half: f64) -> Self {
        Self::Round {
            below: radius,
            above: radius,
            half,
        }
    }
    pub fn volume(self) -> f64 {
        match self {
            Self::Box(h) => 8. * h.x * h.y * h.z,
            Self::Round {
                below: a,
                above: b,
                half,
            } => 2. * half * PI * (a * a + a * b + b * b) / 3.,
            Self::Roof(h) => 8. * h.x * h.y * h.z / 3.,
            Self::Ball(r) => 4. / 3. * PI * r.powi(3),
        }
    }
    /// Its point that lies furthest that way, from its middle.
    fn end(self, way: DVec3) -> DVec3 {
        match self {
            Self::Box(h) => h * way.signum(),
            Self::Round { below, above, half } => {
                let side = DVec3::new(way.x, 0., way.z).normalize_or_zero();
                let [low, high] = [
                    side * below - DVec3::Y * half,
                    side * above + DVec3::Y * half,
                ];
                if low.dot(way) > high.dot(way) {
                    low
                } else {
                    high
                }
            }
            Self::Roof(h) => {
                let (tip, low) = (
                    DVec3::Y * 1.5 * h.y,
                    h * DVec3::new(way.x.signum(), -0.5, way.z.signum()),
                );
                if tip.dot(way) > low.dot(way) {
                    tip
                } else {
                    low
                }
            }
            Self::Ball(r) => way.normalize_or_zero() * r,
        }
    }
    /// Moments about its own middle for 1 kg, filled evenly. A cone counts as a
    /// tube of its mean radius.
    fn gyration(self) -> DVec3 {
        match self {
            Self::Box(h) => {
                DVec3::new(
                    h.y * h.y + h.z * h.z,
                    h.x * h.x + h.z * h.z,
                    h.x * h.x + h.y * h.y,
                ) / 3.
            }
            Self::Round {
                below: a,
                above: b,
                half,
            } => {
                let r2 = ((a + b) / 2.).powi(2);
                let side = r2 / 4. + half * half / 3.;
                DVec3::new(side, r2 / 2., side)
            }
            Self::Roof(h) => {
                let up = 0.15 * h.y * h.y;
                DVec3::new(
                    up + h.z * h.z / 5.,
                    (h.x * h.x + h.z * h.z) / 5.,
                    up + h.x * h.x / 5.,
                )
            }
            Self::Ball(r) => DVec3::splat(0.4 * r * r),
        }
    }
}

/// What the ship has of one liquid. All tanks of a store are joined, so they
/// stand equally full.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Store {
    pub name: &'static str,
    pub oxygen: bool,
    /// kg when full.
    pub full: f64,
    /// Pa kept over the liquid.
    pub pressure: f64,
    /// A screen holds the liquid at the outlet even without weight.
    pub screen: bool,
    /// The store that fills this one up.
    pub from: Option<usize>,
    /// Share of the full load that it has when the ship is new.
    pub begins: f64,
}

/// Engines that are ordered together.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Set {
    /// Large ones for speed.
    Main,
    /// Small ones that can hover.
    Landing,
    /// Thrusters that turn and shift the ship.
    Jets,
    /// Those of a stage below.
    Booster,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Motor {
    pub set: Set,
    /// N in a vacuum, Pa in the chamber, exit over throat.
    pub thrust: f64,
    pub chamber: f64,
    pub area: f64,
    /// Behind pumps, or pushed by its tanks.
    pub pumped: bool,
    /// Oxygen and methane.
    pub from: [usize; 2],
    /// Which way it pushes the ship.
    pub way: DVec3,
    /// How far it swings, rad.
    pub swing: f64,
}

/// A strut that gives way at a steady force and stays short, with a foot on a
/// ball joint.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Strut {
    /// N at which it gives way, and m over which it does.
    pub force: f64,
    pub stroke: f64,
    /// Middle of the foot's sole when it is out, and its radius.
    pub foot: DVec3,
    pub radius: f64,
    /// How much higher the sole is when it is folded.
    pub fold: f64,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Kind {
    /// Frame, walls and what never moves.
    Hull,
    /// This share of a store.
    Tank {
        store: usize,
        share: f64,
    },
    Motor(Motor),
    Leg(Strut),
    /// Holds people. Where their eyes are, and which way they look.
    Cabin {
        eye: DVec3,
        look: DVec3,
    },
    /// Rungs from the ground to a door: its two ends.
    Ladder {
        foot: DVec3,
        door: DVec3,
    },
    /// Opens about an edge, by this angle in rad.
    Ramp {
        hinge: DVec3,
        axis: DVec3,
        open: f64,
    },
    /// Spinning wheels that turn the ship without fuel: N m, and N m s they hold
    /// about each axis.
    Wheels {
        torque: f64,
        hold: f64,
    },
    Cargo,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Part {
    pub name: &'static str,
    /// The part it hangs on. The first has none.
    pub on: Option<usize>,
    pub form: Form,
    pub at: DVec3,
    pub turn: DQuat,
    /// kg without what is in it.
    pub mass: f64,
    /// N that its link bears, and N m, before it tears off.
    pub bears: [f64; 2],
    /// A link that lets go when the pilot drops the stage behind it.
    pub stage: bool,
    pub kind: Kind,
}

/// A piece of skin that meets the air.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Skin {
    pub part: usize,
    pub at: DVec3,
    /// Outwards.
    pub normal: DVec3,
    /// m²
    pub area: f64,
    /// Covered as long as this part is there.
    pub under: Option<usize>,
    pub cover: Cover,
}
/// What the skin is made of.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Cover {
    /// J/(m² K) of what gets hot, and the share of heat rays it gives off.
    pub holds: f64,
    pub dark: f64,
    /// K that it stands again and again.
    pub limit: f64,
}
impl Cover {
    /// Black tiles of the Space Shuttle: 144 kg/m³, 6 cm thick here, 1260 °C.
    pub const TILE: Self = Self {
        holds: 144. * 0.06 * 1050.,
        dark: 0.85,
        limit: 1533.,
    };
    /// Its white blankets, 2.5 cm of the same fibre, 650 °C.
    pub const BLANKET: Self = Self {
        holds: 144. * 0.025 * 1050.,
        dark: 0.8,
        limit: 923.,
    };
    /// 4 mm of bare steel, 1100 K.
    pub const STEEL: Self = Self {
        holds: 7900. * 0.004 * 500.,
        dark: 0.6,
        limit: 1100.,
    };
}

/// Everything about a ship that does not change in flight.
#[derive(Clone, Debug, Default)]
pub struct Design {
    pub name: &'static str,
    pub parts: Vec<Part>,
    pub stores: Vec<Store>,
    pub skin: Vec<Skin>,
    /// Hard points that can hit the ground, each of a part.
    pub corners: Vec<(usize, DVec3)>,
    /// Width of the face it turns to the air, for heat, m.
    pub width: f64,
}

const UP: DVec3 = DVec3::Y;

impl Design {
    pub fn add(&mut self, part: Part) -> usize {
        self.parts.push(part);
        self.parts.len() - 1
    }
    fn hull(
        &mut self,
        name: &'static str,
        on: Option<usize>,
        form: Form,
        at: DVec3,
        mass: f64,
    ) -> usize {
        self.add(Part {
            name,
            on,
            form,
            at,
            turn: DQuat::IDENTITY,
            mass,
            bears: [f64::INFINITY; 2],
            stage: false,
            kind: Kind::Hull,
        })
    }
    /// The walls of a box as skin, each in `n` by `n` pieces.
    fn walls(
        &mut self,
        part: usize,
        low: DVec3,
        high: DVec3,
        n: usize,
        cover: impl Fn(DVec3) -> Cover,
    ) {
        let (middle, half) = ((low + high) / 2., (high - low) / 2.);
        for normal in [
            DVec3::X,
            DVec3::NEG_X,
            DVec3::Y,
            DVec3::NEG_Y,
            DVec3::Z,
            DVec3::NEG_Z,
        ] {
            let (a, b) = (
                DVec3::new(normal.y.abs(), normal.z.abs(), normal.x.abs()),
                DVec3::new(normal.z.abs(), normal.x.abs(), normal.y.abs()),
            );
            let area = 4. * half.dot(a) * half.dot(b) / (n * n) as f64;
            for i in 0..n * n {
                let place = |k: usize| (2 * k + 1) as f64 / n as f64 - 1.;
                let at = middle + half * (normal + a * place(i % n) + b * place(i / n));
                self.skin.push(Skin {
                    part,
                    at,
                    normal,
                    area,
                    under: None,
                    cover: cover(normal),
                });
            }
        }
    }
    /// The first ship: a flat lander that carries a pickup, a boat and people.
    /// 15.5 t dry, 112 t of methane and oxygen, 2.3 t of cargo.
    pub fn lander() -> Self {
        let mut d = Self {
            name: "Lander",
            width: 8.,
            ..Self::default()
        };
        let v = DVec3::new;
        // Pushed by helium at first, the small engines and the jets drink from
        // stores of their own with a screen, so they start without weight. The
        // main tanks fill these up.
        d.stores = vec![
            Store {
                name: "oxygen",
                oxygen: true,
                full: 82.6e3,
                pressure: 3e5,
                screen: false,
                from: None,
                begins: 1.,
            },
            Store {
                name: "methane",
                oxygen: false,
                full: 23.6e3,
                pressure: 3e5,
                screen: false,
                from: None,
                begins: 1.,
            },
            Store {
                name: "oxygen for landing",
                oxygen: true,
                full: 4.51e3,
                pressure: 20e5,
                screen: true,
                from: Some(0),
                begins: 1.,
            },
            Store {
                name: "methane for landing",
                oxygen: false,
                full: 1.29e3,
                pressure: 20e5,
                screen: true,
                from: Some(1),
                begins: 1.,
            },
        ];
        let frame = d.hull(
            "frame",
            None,
            Form::Box(v(3.9, 0.35, 3.9)),
            v(0., 1.35, 0.),
            2.952e3,
        );
        let walls = d.hull(
            "walls",
            Some(frame),
            Form::Box(v(3.9, 2.6, 3.9)),
            v(0., 4.2, 0.),
            2.0e3,
        );
        let part = |name, on, form, at, mass, bears: f64, kind| Part {
            name,
            on: Some(on),
            form,
            at,
            turn: DQuat::IDENTITY,
            mass,
            bears: [bears, bears * 2.],
            stage: false,
            kind,
        };
        // Full tanks press with 25 t and more at 4 g.
        for (x, z) in [(1., 1.), (-1., 1.), (1., -1.), (-1., -1.)] {
            d.add(part(
                "oxygen tank",
                frame,
                Form::tube(1.2, 2.13),
                v(2.7 * x, 3.85, 2.7 * z),
                520.,
                1.6e6,
                Kind::Tank {
                    store: 0,
                    share: 0.25,
                },
            ));
        }
        for x in [1., -1.] {
            d.add(part(
                "methane tank",
                frame,
                Form::tube(1.2, 2.13),
                v(2.7 * x, 3.85, 0.),
                400.,
                1e6,
                Kind::Tank {
                    store: 1,
                    share: 0.34,
                },
            ));
        }
        let mut top = part(
            "methane tank",
            walls,
            Form::tube(1.15, 2.4),
            v(0., 4.75, -1.3),
            420.,
            1e6,
            Kind::Tank {
                store: 1,
                share: 0.32,
            },
        );
        top.turn = DQuat::from_rotation_x(PI / 2.);
        d.add(top);
        // Small and strong, in the gaps between the large ones.
        for x in [1., -1.] {
            d.add(part(
                "oxygen bottle",
                walls,
                Form::Ball(0.8),
                v(1.75 * x, 6.0, -0.2),
                110.,
                4e5,
                Kind::Tank {
                    store: 2,
                    share: 0.5,
                },
            ));
            d.add(part(
                "methane bottle",
                walls,
                Form::Ball(0.76),
                v(1.75 * x, 6.0, -2.6),
                95.,
                4e5,
                Kind::Tank {
                    store: 3,
                    share: 0.5,
                },
            ));
        }
        let eye = v(0.45, 5.3, 3.2);
        let cabin = part(
            "cabin",
            walls,
            Form::Box(v(1.4, 1.15, 1.3)),
            v(0., 4.7, 2.6),
            1.6e3,
            6e5,
            Kind::Cabin {
                eye,
                look: DVec3::Z,
            },
        );
        let cabin = d.add(cabin);
        d.add(part(
            "wheels",
            frame,
            Form::Box(v(0.6, 0.3, 0.6)),
            v(0., 1.35, -2.8),
            816.,
            2e5,
            Kind::Wheels {
                torque: 258.,
                hold: 4760.,
            },
        ));
        d.add(part(
            "stores",
            frame,
            Form::Box(v(1.3, 0.3, 1.5)),
            v(0., 1.35, 0.4),
            1.25e3,
            3e5,
            Kind::Hull,
        ));
        for (x, z) in [(1., 1.), (-1., 1.), (1., -1.), (-1., -1.)] {
            let motor = Motor {
                set: Set::Main,
                thrust: 250e3,
                chamber: 200e5,
                area: 60.,
                pumped: true,
                from: [0, 1],
                way: UP,
                swing: 6_f64.to_radians(),
            };
            let form = Form::Round {
                below: 0.37,
                above: 0.15,
                half: 0.55,
            };
            d.add(part(
                "main engine",
                frame,
                form,
                v(2.7 * x, 1.6, 1.25 * z),
                230.,
                6e5,
                Kind::Motor(motor),
            ));
        }
        for x in [1., -1.] {
            for z in [-2.4, -0.8, 0.8, 2.4] {
                // Out by 10 degrees, past the skin and the feet.
                let way = v(
                    -x * 10_f64.to_radians().sin(),
                    10_f64.to_radians().cos(),
                    0.,
                );
                let motor = Motor {
                    set: Set::Landing,
                    thrust: 12e3,
                    chamber: 12e5,
                    area: 80.,
                    pumped: false,
                    from: [2, 3],
                    way,
                    swing: 0.,
                };
                let form = Form::Round {
                    below: 0.37,
                    above: 0.08,
                    half: 0.45,
                };
                d.add(part(
                    "landing engine",
                    walls,
                    form,
                    v(4.2 * x, 5.3, z),
                    45.,
                    1e5,
                    Kind::Motor(motor),
                ));
            }
        }
        // Outside of the posts at the corners, which end at 3.84.
        for (x, z) in [(1., 1.), (-1., 1.), (1., -1.), (-1., -1.)] {
            let quad = d.add(part(
                "jets",
                walls,
                Form::Box(v(0.2, 0.2, 0.2)),
                v(4.15 * x, 3.6, 4.15 * z),
                40.,
                5e4,
                Kind::Hull,
            ));
            for way in [UP, -UP, v(-x, 0., 0.), v(0., 0., -z)] {
                let motor = Motor {
                    set: Set::Jets,
                    thrust: 4e3,
                    chamber: 12e5,
                    area: 80.,
                    pumped: false,
                    from: [2, 3],
                    way,
                    swing: 0.,
                };
                let form = Form::Round {
                    below: 0.21,
                    above: 0.05,
                    half: 0.2,
                };
                d.add(part(
                    "jet",
                    quad,
                    form,
                    v(4.15 * x, 3.6, 4.15 * z) - way * 0.35,
                    12.,
                    5e4,
                    Kind::Motor(motor),
                ));
            }
        }
        for (x, z) in [(1., 1.), (-1., 1.), (1., -1.), (-1., -1.)] {
            let foot = v(3.54 * x, 0., 3.54 * z);
            let strut = Strut {
                force: 110e3,
                stroke: 0.6,
                foot,
                radius: 0.64,
                fold: 0.95,
            };
            d.add(part(
                "leg",
                frame,
                Form::tube(0.12, 0.7),
                v(3.54 * x, 0.75, 3.54 * z),
                290.,
                4e5,
                Kind::Leg(strut),
            ));
        }
        let hinge = v(0., 1., 3.95);
        d.add(part(
            "ramp",
            frame,
            Form::Box(v(1.45, 1.25, 0.06)),
            v(0., 2.3, 3.95),
            350.,
            8e4,
            Kind::Ramp {
                hinge,
                axis: DVec3::X,
                open: 2.0,
            },
        ));
        d.add(part(
            "ladder",
            cabin,
            Form::Box(v(0.25, 1.8, 0.05)),
            v(-1.75, 2.5, 4.),
            30.,
            2e4,
            Kind::Ladder {
                foot: v(-1.75, 0.3, 4.),
                door: v(-1.05, 4.1, 3.9),
            },
        ));
        d.add(part(
            "pickup",
            frame,
            Form::Box(v(0.9, 0.7, 2.4)),
            v(0., 1.9, 0.6),
            1.65e3,
            2e5,
            Kind::Cargo,
        ));
        d.add(part(
            "boat",
            walls,
            Form::Box(v(0.7, 0.25, 1.6)),
            v(0., 3.3, -1.8),
            450.,
            5e4,
            Kind::Cargo,
        ));
        d.add(part(
            "crew",
            cabin,
            Form::Box(v(0.3, 0.6, 0.3)),
            v(0.45, 4.7, 3.),
            200.,
            5e4,
            Kind::Cargo,
        ));
        // Black below, where it meets the air, and white above.
        d.walls(walls, v(-4., 1., -4.), v(4., 7., 4.), 3, |n| {
            if n.y < 0. {
                Cover::TILE
            } else {
                Cover::BLANKET
            }
        });
        // A bump under its belly.
        d.corners.push((frame, v(0., 1., 0.)));
        d
    }
    /// A copy of this design with its engines, tanks, dry mass, wheels and legs
    /// scaled to the player's choices. At the defaults it matches `self` exactly.
    pub fn tuned(&self, p: crate::PartsParams) -> Self {
        let base = crate::PartsParams::default();
        let mut d = self.clone();
        if p == base {
            return d;
        }
        let main_fuel = p.main_fuel / base.main_fuel;
        let landing_fuel = p.landing_fuel / base.landing_fuel;
        let booster_fuel = p.booster_fuel / base.booster_fuel;
        for (i, s) in d.stores.iter_mut().enumerate() {
            let scale = match i {
                0 | 1 => main_fuel,
                2 | 3 => landing_fuel,
                _ => booster_fuel,
            };
            s.full *= scale;
        }
        let leg_scale = (p.leg_strength / base.leg_strength).max(1.);
        let foot_scale = (p.booster_leg_strength / base.booster_leg_strength).max(1.);
        for part in &mut d.parts {
            part.mass *= p.dry_mass;
            match &mut part.kind {
                Kind::Motor(m) => {
                    m.thrust = match m.set {
                        Set::Main => p.main_thrust,
                        Set::Landing => p.landing_thrust,
                        Set::Jets => p.jet_thrust,
                        Set::Booster => p.booster_thrust,
                    };
                }
                Kind::Leg(s) => {
                    if part.name == "foot" {
                        s.force = p.booster_leg_strength;
                        part.bears = part.bears.map(|b| b * foot_scale);
                    } else {
                        s.force = p.leg_strength;
                        s.stroke = p.leg_stroke;
                        part.bears = part.bears.map(|b| b * leg_scale);
                    }
                }
                Kind::Wheels { torque, .. } => {
                    *torque = p.wheel_torque;
                }
                _ => {}
            }
        }
        d
    }
    /// The same on the stage that lifts it off the Earth: 24 t dry, 320 t of
    /// methane and oxygen, 5.7 MN at sea level, and with a pointed cover of 1.7 t
    /// on its roof. The first cut drops the stage and the second the cover.
    pub fn on_booster() -> Self {
        let mut d = Self {
            name: "Lander on its booster",
            ..Self::lander()
        };
        let v = DVec3::new;
        // It fills its main tanks up in orbit.
        for s in &mut d.stores[..2] {
            s.begins = 0.75;
        }
        let first = d.stores.len();
        d.stores.push(Store {
            name: "oxygen of the booster",
            oxygen: true,
            full: 249e3,
            pressure: 3e5,
            screen: false,
            from: None,
            begins: 1.,
        });
        d.stores.push(Store {
            name: "methane of the booster",
            oxygen: false,
            full: 71e3,
            pressure: 3e5,
            screen: false,
            from: None,
            begins: 1.,
        });
        // 3.1 m wide around: 218 m³ of oxygen below and 168 m³ of methane above.
        let ring = Form::Round {
            below: 3.1,
            above: 3.9,
            half: 0.6,
        };
        let tube = |half: f64| Form::tube(3.1, half);
        let mut ring = Part {
            name: "ring",
            on: Some(0),
            form: ring,
            at: v(0., 0.4, 0.),
            turn: DQuat::IDENTITY,
            mass: 1.6e3,
            bears: [2e7, 2e7],
            stage: true,
            kind: Kind::Hull,
        };
        let ring_at = d.add(ring);
        ring.stage = false;
        let methane = d.add(Part {
            name: "methane tank",
            on: Some(ring_at),
            form: tube(2.95),
            at: v(0., -3.15, 0.),
            mass: 4.6e3,
            bears: [2.5e7, 3e7],
            kind: Kind::Tank {
                store: first + 1,
                share: 1.,
            },
            ..ring
        });
        let oxygen = d.add(Part {
            name: "oxygen tank",
            on: Some(methane),
            form: tube(3.8),
            at: v(0., -9.9, 0.),
            mass: 6.0e3,
            bears: [2.5e7, 3e7],
            kind: Kind::Tank {
                store: first,
                share: 1.,
            },
            ..ring
        });
        let tail = d.add(Part {
            name: "tail",
            on: Some(oxygen),
            form: tube(0.9),
            at: v(0., -14.6, 0.),
            mass: 4.01e3,
            bears: [2.5e7, 3e7],
            ..ring
        });
        for k in 0..7 {
            let (s, c) = (f64::from(k) * PI / 3.).sin_cos();
            let r = if k == 6 { 0. } else { 2.1 };
            let motor = Motor {
                set: Set::Booster,
                thrust: 885e3,
                chamber: 250e5,
                area: 30.,
                pumped: true,
                from: [first, first + 1],
                way: UP,
                swing: 6_f64.to_radians(),
            };
            let form = Form::Round {
                below: 0.45,
                above: 0.2,
                half: 0.8,
            };
            d.add(Part {
                name: "booster engine",
                on: Some(tail),
                form,
                at: v(r * c, -16., r * s),
                mass: 850.,
                bears: [2e6, 2e6],
                kind: Kind::Motor(motor),
                ..ring
            });
        }
        // It stands on the ground by four feet that hardly give way.
        for (x, z) in [(1., 1.), (-1., 1.), (1., -1.), (-1., -1.)] {
            let strut = Strut {
                force: 6e6,
                stroke: 0.05,
                foot: v(2.5 * x, -17., 2.5 * z),
                radius: 1.,
                fold: 1.8,
            };
            d.add(Part {
                name: "foot",
                on: Some(tail),
                form: Form::tube(0.3, 0.8),
                at: v(2.5 * x, -16.1, 2.5 * z),
                mass: 460.,
                bears: [9e6, 9e6],
                kind: Kind::Leg(strut),
                ..ring
            });
        }
        // A flat roof would cost it 600 m/s in the air. As heavy for its skin as
        // the cover of a Falcon 9, 10 kg for a square metre.
        let half = v(4., 5., 4.);
        let nose = d.add(Part {
            name: "nose",
            on: Some(1),
            form: Form::Roof(half),
            at: v(0., 7. + half.y / 2., 0.),
            mass: 1.72e3,
            bears: [2e6, 5e6],
            stage: true,
            ..ring
        });
        for piece in &mut d.skin {
            if piece.normal.y != 0. {
                piece.under = Some(if piece.normal.y < 0. { ring_at } else { nose });
            }
        }
        // Its four faces, in pieces of half their height.
        for side in [DVec3::X, DVec3::NEG_X, DVec3::Z, DVec3::NEG_Z] {
            let (long, along) = (half.x.hypot(2. * half.y), side.cross(DVec3::Y));
            let normal = (side * 2. * half.y + UP * half.x) / long;
            // Low down two of them side by side.
            for (up, wide, share) in [
                (0.22, 0.45, 0.375),
                (0.22, -0.45, 0.375),
                (2. / 3., 0., 0.25),
            ] {
                let at = side * half.x * (1. - up)
                    + UP * (7. + 2. * half.y * up)
                    + along * (half.x * wide);
                d.skin.push(Skin {
                    part: nose,
                    at,
                    normal,
                    area: half.x * long * share,
                    under: None,
                    cover: Cover::STEEL,
                });
            }
        }
        // A round wall of 12 flat pieces in 4 storeys.
        for (part, low, high) in [
            (methane, -6.1, -3.1),
            (methane, -3.1, -0.2),
            (oxygen, -13.7, -9.9),
            (oxygen, -9.9, -6.1),
            (tail, -15.5, -13.7),
        ] {
            for k in 0..12 {
                let (s, c) = (f64::from(k) * PI / 6.).sin_cos();
                let normal = v(c, 0., s);
                let area = 2. * PI * 3.1 / 12. * (high - low);
                d.skin.push(Skin {
                    part,
                    at: normal * 3.1 + UP * ((low + high) / 2.),
                    normal,
                    area,
                    under: None,
                    cover: Cover::STEEL,
                });
            }
        }
        for k in 0..4 {
            let (s, c) = ((f64::from(k) + 0.5) * PI / 2.).sin_cos();
            let (at, area) = (v(2. * c, 0., 2. * s), PI * 3.1 * 3.1 / 4.);
            d.skin.push(Skin {
                part: ring_at,
                at: at + UP,
                normal: UP,
                area,
                under: Some(0),
                cover: Cover::STEEL,
            });
            d.skin.push(Skin {
                part: tail,
                at: at - UP * 15.5,
                normal: -UP,
                area,
                under: None,
                cover: Cover::STEEL,
            });
        }
        d
    }
    /// Points that touch the ground first when only these parts are left, with
    /// the part that each belongs to. Feet are none of them.
    pub fn hard(&self, has: &[bool]) -> Vec<(usize, DVec3)> {
        // Legs and engines give way, and only count where nothing else is left.
        let soft = |p: &Part| matches!(p.kind, Kind::Leg(_) | Kind::Motor(_));
        let left = || self.parts.iter().enumerate().filter(|(i, _)| has[*i]);
        let firm = left().any(|(_, p)| !soft(p));
        let mut found: Vec<(usize, DVec3)> =
            self.corners.iter().filter(|c| has[c.0]).copied().collect();
        for n in (0..27).filter(|n| *n != 13) {
            let way = DVec3::new(
                f64::from(n % 3 - 1),
                f64::from(n / 3 % 3 - 1),
                f64::from(n / 9 - 1),
            );
            let ends = left()
                .filter(|(_, p)| !firm || !soft(p))
                .map(|(i, p)| (i, p.at + p.turn * p.form.end(p.turn.inverse() * way)));
            let Some(end) = ends.max_by(|a, b| a.1.dot(way).total_cmp(&b.1.dot(way))) else {
                continue;
            };
            if found.iter().all(|f| f.1.distance(end.1) > 0.1) {
                found.push(end);
            }
        }
        found
    }
    /// Everything that hangs on a part, itself included.
    pub fn behind(&self, part: usize) -> Vec<bool> {
        let mut with = vec![false; self.parts.len()];
        with[part] = true;
        // A part always comes after the one it hangs on.
        for (i, p) in self.parts.iter().enumerate() {
            if p.on.is_some_and(|on| with[on]) {
                with[i] = true;
            }
        }
        with
    }
}

/// Mass, where its middle is, and how it resists being turned about that.
#[derive(Clone, Copy, Debug)]
pub struct Weighed {
    pub mass: f64,
    pub centre: DVec3,
    /// kg m² in the axes of the ship.
    pub inertia: DMat3,
    pub inverse: DMat3,
}

/// A lump that is part of a sum.
#[derive(Clone, Copy, Debug)]
pub struct Lump {
    pub mass: f64,
    pub at: DVec3,
    inertia: DMat3,
}
impl Lump {
    pub fn new(form: Form, turn: DQuat, at: DVec3, mass: f64) -> Self {
        let r = DMat3::from_quat(turn);
        Self {
            mass,
            at,
            inertia: r * DMat3::from_diagonal(form.gyration() * mass) * r.transpose(),
        }
    }
}

impl From<&Weighed> for Lump {
    fn from(w: &Weighed) -> Self {
        Self {
            mass: w.mass,
            at: w.centre,
            inertia: w.inertia,
        }
    }
}

/// `r² - r rᵀ`, which times a mass is what it adds from a distance.
fn spread(r: DVec3) -> DMat3 {
    let outer = DMat3::from_cols(r * r.x, r * r.y, r * r.z);
    DMat3::from_diagonal(DVec3::splat(r.length_squared())) - outer
}

impl Weighed {
    pub fn sum(lumps: impl Iterator<Item = Lump> + Clone) -> Self {
        let mass: f64 = lumps.clone().map(|l| l.mass).sum();
        let centre = lumps.clone().map(|l| l.at * l.mass).sum::<DVec3>() / mass;
        let mut inertia = DMat3::ZERO;
        for l in lumps {
            inertia += l.inertia + spread(l.at - centre) * l.mass;
        }
        Self {
            mass,
            centre,
            inertia,
            inverse: inertia.inverse(),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_ships_weigh_what_their_design_says() {
        let sum = |d: &Design| d.parts.iter().map(|p| p.mass).sum::<f64>();
        let cargo = |d: &Design| {
            d.parts
                .iter()
                .filter(|p| p.kind == Kind::Cargo)
                .map(|p| p.mass)
                .sum::<f64>()
        };
        let (ship, stack) = (Design::lander(), Design::on_booster());
        assert!(
            (cargo(&ship) - 2300.).abs() < 1.,
            "{} kg of cargo",
            cargo(&ship)
        );
        assert!(
            (sum(&ship) - cargo(&ship) - 15.5e3).abs() < 10.,
            "{} kg dry",
            sum(&ship) - cargo(&ship)
        );
        assert!(
            (sum(&stack) - sum(&ship) - 24e3 - 1720.).abs() < 10.,
            "{} kg of booster",
            sum(&stack) - sum(&ship)
        );
        let full = |d: &Design, from| d.stores[from..].iter().map(|s| s.full).sum::<f64>();
        assert!((full(&ship, 0) - 112e3).abs() < 10. && (full(&stack, 4) - 320e3).abs() < 10.);
    }
    /// Whatever burns 3.5 kg of oxygen with each kg of methane leaves neither behind.
    #[test]
    fn the_small_stores_run_dry_together() {
        let d = Design::lander();
        let [oxygen, methane] = [2, 3].map(|i| d.stores[i].full);
        assert!((oxygen + methane - 5.8e3).abs() < 1.);
        assert!(
            (oxygen - 3.5 * methane).abs() < 0.002 * oxygen,
            "{oxygen} and {methane}"
        );
    }
    #[test]
    fn the_jets_clear_the_corner_posts() {
        let d = Design::lander();
        for p in d.parts.iter().filter(|p| p.name == "jets") {
            let Form::Box(half) = p.form else {
                panic!("a pod is a box")
            };
            assert!(p.at.x.abs() - half.x > 3.84 && p.at.z.abs() - half.z > 3.84);
        }
        let stack = Design::on_booster();
        let feet = stack.parts.iter().filter(|p| p.name == "foot");
        assert!(feet.clone().count() == 4);
        for p in feet {
            assert!(matches!(p.kind, Kind::Leg(s) if s.fold > 1. && s.foot.y == -17.));
        }
    }
    #[test]
    fn every_store_fits_into_its_tanks() {
        for d in [Design::lander(), Design::on_booster()] {
            for (i, s) in d.stores.iter().enumerate() {
                let tanks = || {
                    d.parts.iter().filter_map(move |p| match p.kind {
                        Kind::Tank { store, share } if store == i => Some((share, p.form.volume())),
                        _ => None,
                    })
                };
                assert!(
                    (tanks().map(|t| t.0).sum::<f64>() - 1.).abs() < 1e-9,
                    "{}",
                    s.name
                );
                // At 95 and 112 K.
                let need = s.full / if s.oxygen { 1117. } else { 422. };
                for (share, room) in tanks() {
                    assert!(
                        room > 1.01 * need * share,
                        "{}: {room} m³ for {}",
                        s.name,
                        need * share
                    );
                }
            }
        }
    }
    #[test]
    fn a_heap_of_lumps_turns_like_a_box() {
        // Eight boxes make one of twice the size.
        let h = DVec3::new(0.5, 1., 1.5);
        let small = (0..8).map(|i| {
            let side = |k: i32| f64::from((i >> k & 1) * 2 - 1);
            Lump::new(
                Form::Box(h),
                DQuat::IDENTITY,
                h * DVec3::new(side(0), side(1), side(2)) + DVec3::X * 7.,
                10.,
            )
        });
        let sum = Weighed::sum(small);
        let one = Weighed::sum(std::iter::once(Lump::new(
            Form::Box(h * 2.),
            DQuat::IDENTITY,
            DVec3::X * 7.,
            80.,
        )));
        assert!(
            (sum.centre - one.centre).length() < 1e-12
                && (sum.inertia - one.inertia).abs_diff_eq(DMat3::ZERO, 1e-9)
        );
    }
}
