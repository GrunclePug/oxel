//! What things are made of. Each is one file of `assets/things`, with its credits beside it.
use super::{
    frame::{Built, Frame, Knot, Member},
    model,
};
use glam::{DVec3, dvec3};
use crate::{Section, Stuff};
use std::{f64::consts::PI, sync::OnceLock};

/// What holds it where it stands.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Hold {
    /// Nothing but its weight. It climbs out of its bed when it is pushed along.
    Loose,
    /// Its weight for now, and that of what is in the ground.
    Fixed,
    /// The same with a foot of concrete, its radius and depth in m.
    Cast([f64; 2]),
    /// Part of a building. Nothing ever moves it.
    Built,
}
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Matter {
    /// kg/m³ of its hulls, hollows included.
    pub density: f64,
    /// Against another body.
    pub friction: f64,
    pub hold: Hold,
}
/// Granite and gneiss. The friction of rubber and of rock on rock is 0.6 to 0.85
/// (Byerlee 1978 for the latter).
pub const GRANITE: Matter = Matter {
    density: 2650.,
    friction: 0.7,
    hold: Hold::Loose,
};

const CONCRETE: Matter = Matter {
    density: 2400.,
    ..GRANITE
};
const PINE: Matter = Matter {
    density: 650.,
    friction: 0.5,
    hold: Hold::Fixed,
};
/// 25 kg of steel tube and sheet, in a foot of concrete.
const SIGN: Matter = Matter {
    density: 725.,
    friction: 0.4,
    hold: Hold::Cast([0.2, 0.5]),
};
/// A plate on a post of 60 mm tube, as wide as high, whose lower edge is so high above the
/// ground. Two clamps hold it.
fn sign(size: f64, low: f64) -> Frame {
    /// M8 bolts of class 4.6 break at 400 MPa over 36.6 mm² (EN ISO 898-1 2013), and each
    /// clamp has two.
    const CLAMP: f64 = 2. * 400e6 * 36.6e-6;
    /// Bolts as tight as they may be would hold it with three times as much. How tight they
    /// are is a guess.
    const RUBS: f64 = 30.;
    /// The middle of the plate is so far before that of the post, m.
    const BEFORE: f64 = 0.041;
    let post = Member {
        ends: [dvec3(0., -0.5, 0.), dvec3(0., low + size + 0.04, 0.)],
        section: Section::tube(0.03, 0.002),
        stuff: Stuff::STEEL,
    };
    let plate = Member {
        ends: [dvec3(0., low, BEFORE), dvec3(0., low + size, BEFORE)],
        // As heavy as a sheet of 2 mm. Its rims make it that stiff.
        section: Section {
            wall: Some(0.001),
            ..Section::board([0.5 * size, 0.011])
        },
        stuff: Stuff::STEEL,
    };
    let clamp = |share: f64| Knot {
        members: [0, 1],
        at: dvec3(0., low + share * size, 0.03),
        bears: CLAMP,
        rubs: RUBS,
    };
    Frame {
        members: vec![post, plate],
        knots: vec![clamp(0.2), clamp(0.8)],
        pitch: None,
    }
}
/// A mooring pile of pine driven into the bed.
fn mooring() -> Frame {
    Frame {
        members: vec![Member {
            ends: [dvec3(0., -1.5, 0.), dvec3(0., 0.9, 0.)],
            section: Section::round(0.136),
            stuff: Stuff::WOOD,
        }],
        knots: vec![],
        pitch: None,
    }
}
/// A bay of a fence of split rails. They lie between pairs of stakes, tied with withies.
fn rails() -> Frame {
    /// Softwood of class T14 bears 14 MPa along its grain and 0.4 MPa across (EN 338 2016).
    const GRAIN: [f64; 2] = [14e6, 0.4e6];
    /// Who twists a twig of spruce until it is soft turns its fibres by so much against the
    /// pull, a guess.
    const TWIST: f64 = 30.;
    /// Diameter of one twisted spruce shoot, m, and how many strands hold a rail.
    const THICK: f64 = 0.012;
    const STRANDS: f64 = 2.;
    /// A rail turns in them with ease. A guess.
    const RUBS: f64 = 3.;
    const PAIRS: [f64; 2] = [-0.6, 0.6];
    const COUNT: usize = 6;
    let rise = 15_f64.to_radians().tan();
    // Askew to its grain wood bears what Hankinson says (1921).
    let (sin, cos) = TWIST.to_radians().sin_cos();
    let askew = GRAIN[0] * GRAIN[1] / (GRAIN[0] * sin * sin + GRAIN[1] * cos * cos);
    let withy = STRANDS * askew * PI / 4. * THICK * THICK;
    let mut members = vec![];
    for x in PAIRS {
        members.extend([0.094, -0.094].map(|z| Member {
            ends: [dvec3(x, -0.5, z), dvec3(x, 1.57, z)],
            section: Section::round(0.029),
            stuff: Stuff::WOOD,
        }));
    }
    let mut knots = vec![];
    for k in 0..COUNT {
        let middle = (k as f64 + 0.5) * 0.4 - 1.2;
        let on = |x: f64| dvec3(x, 0.615 + rise * (x - middle), 0.);
        // Each stake holds every other rail.
        knots.extend([0, 1].map(|pair| Knot {
            members: [2 * pair + (k + pair) % 2, members.len()],
            at: on(PAIRS[pair]),
            bears: withy,
            rubs: RUBS,
        }));
        members.push(Member {
            ends: [on(middle - 1.69), on(middle + 1.69)],
            section: Section::round(0.037),
            stuff: Stuff::WOOD,
        });
    }
    Frame {
        members,
        knots,
        pitch: Some(2.4),
    }
}
const fn held(matter: Matter, hold: Hold) -> Matter {
    Matter { hold, ..matter }
}

/// A file, and what it is.
pub struct Kind {
    pub name: &'static str,
    pub glb: &'static [u8],
    pub matter: Matter,
    body: OnceLock<Body>,
    /// The rods that it breaks into. One without stays whole.
    pub frame: Option<fn() -> Frame>,
    built: OnceLock<Option<Built>>,
}
impl std::fmt::Debug for Kind {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(self.name)
    }
}
impl PartialEq for Kind {
    fn eq(&self, other: &Self) -> bool {
        self.name == other.name
    }
}
/// What the world has to know of a file.
#[derive(Debug)]
pub struct Body {
    /// Convex, in metres from the middle of its foot, Y up.
    pub hulls: Vec<Vec<DVec3>>,
    /// The farthest that it goes to the side and from its origin, and its height, m.
    pub wide: f64,
    pub reach: f64,
    pub high: f64,
    /// Whether posts of it go into the ground.
    pub posts: bool,
}
impl Kind {
    pub const fn new(name: &'static str, glb: &'static [u8], matter: Matter) -> Self {
        Self {
            name,
            glb,
            matter,
            body: OnceLock::new(),
            frame: None,
            built: OnceLock::new(),
        }
    }
    /// One that breaks.
    pub const fn framed(
        name: &'static str,
        glb: &'static [u8],
        matter: Matter,
        frame: fn() -> Frame,
    ) -> Self {
        Self {
            name,
            glb,
            matter,
            body: OnceLock::new(),
            frame: Some(frame),
            built: OnceLock::new(),
        }
    }
    pub fn built(&self) -> Option<&Built> {
        let build = || {
            let frame = (self.frame?)();
            let mesh = model::mesh(self.glb).expect("an embedded model keeps the format");
            Some(Built::new(frame, &mesh))
        };
        self.built.get_or_init(build).as_ref()
    }
    pub fn body(&self) -> &Body {
        self.body.get_or_init(|| {
            let hulls = model::hulls(self.glb).expect("an embedded model keeps the format");
            let most = |f: &dyn Fn(&DVec3) -> f64| hulls.iter().flatten().map(f).fold(0., f64::max);
            Body {
                wide: most(&|p| p.x.hypot(p.z)),
                reach: most(&|p| p.length()),
                high: most(&|p| p.y),
                posts: most(&|p| -p.y) > 0.1,
                hulls,
            }
        })
    }
}

/// A kind from the file of its name.
macro_rules! kind {
    ($name:literal, $matter:expr) => {
        Kind::new(
            $name,
            include_bytes!(concat!("../../assets/props/things/", $name, ".glb")),
            $matter,
        )
    };
    ($name:literal, $matter:expr, $frame:expr) => {
        Kind::framed(
            $name,
            include_bytes!(concat!("../../assets/props/things/", $name, ".glb")),
            $matter,
            $frame,
        )
    };
}
pub static COBBLE_A: Kind = kind!("cobble_a", GRANITE);
pub static COBBLE_B: Kind = kind!("cobble_b", GRANITE);
pub static COBBLE_C: Kind = kind!("cobble_c", GRANITE);
pub static ROCK_A: Kind = kind!("rock_a", GRANITE);
pub static ROCK_B: Kind = kind!("rock_b", GRANITE);
pub static ROCK_C: Kind = kind!("rock_c", GRANITE);
pub static BOULDER_A: Kind = kind!("boulder_a", GRANITE);
pub static BOULDER_B: Kind = kind!("boulder_b", GRANITE);
pub static BOULDER_C: Kind = kind!("boulder_c", GRANITE);
/// From cobbles to boulders.
pub static ROCKS: &[&Kind] = &[
    &COBBLE_A, &COBBLE_B, &COBBLE_C, &ROCK_A, &ROCK_B, &ROCK_C, &BOULDER_A, &BOULDER_B, &BOULDER_C,
];

pub static BOLLARD: Kind = kind!("bollard", held(GRANITE, Hold::Fixed));
/// Bolted to a quay.
pub static CLEAT: Kind = kind!(
    "cleat",
    Matter {
        density: 7200.,
        friction: 0.4,
        hold: Hold::Built,
    }
);
/// 60 kg of boards around a drum.
pub static LITTER_BIN: Kind = kind!(
    "litter_bin",
    Matter {
        density: 450.,
        friction: 0.5,
        hold: Hold::Fixed,
    }
);
/// Its origin is on top.
pub static QUAY_BLOCK: Kind = kind!("quay_block", held(CONCRETE, Hold::Built));
/// Pinned to the ground with steel bars.
pub static WHEEL_STOP: Kind = kind!("wheel_stop", held(CONCRETE, Hold::Built));
/// The same with rungs in a slot.
pub static QUAY_LADDER: Kind = kind!("quay_ladder", held(CONCRETE, Hold::Built));
/// Posts of pine in the bed of the lake, with planks across.
pub static JETTY: Kind = kind!("jetty", held(PINE, Hold::Built));
pub static MOORING_POST: Kind = kind!("mooring_post", held(PINE, Hold::Fixed), mooring);
/// 60 kg, cast iron and boards.
pub static BENCH: Kind = kind!("bench", held(PINE, Hold::Fixed));
pub static PICNIC_TABLE: Kind = kind!("picnic_table", held(PINE, Hold::Fixed));
/// Split rails on pairs of thin posts, 50 kg to a bay.
pub static FENCE: Kind = kind!(
    "fence",
    Matter {
        density: 420.,
        ..held(PINE, Hold::Fixed)
    },
    rails
);
/// 280 kg. Its brake is on.
pub static BOAT_TRAILER: Kind = kind!(
    "boat_trailer",
    Matter {
        density: 520.,
        friction: 0.6,
        hold: Hold::Fixed,
    }
);
pub static PARKING_SIGN: Kind = kind!("parking_sign", SIGN, || sign(0.6, 2.2));
pub static ACCESSIBLE_SIGN: Kind = kind!("accessible_sign", SIGN, || sign(0.6, 2.2));
pub static SLIP_SIGN: Kind = kind!("slip_sign", SIGN, || sign(0.4, 1.7));
/// What people made.
pub static FURNITURE: &[&Kind] = &[
    &BOLLARD,
    &CLEAT,
    &LITTER_BIN,
    &QUAY_BLOCK,
    &WHEEL_STOP,
    &QUAY_LADDER,
    &JETTY,
    &MOORING_POST,
    &BENCH,
    &PICNIC_TABLE,
    &FENCE,
    &BOAT_TRAILER,
    &PARKING_SIGN,
    &ACCESSIBLE_SIGN,
    &SLIP_SIGN,
];

/// Those that have a file.
pub fn all() -> impl Iterator<Item = &'static Kind> {
    ROCKS.iter().chain(FURNITURE).copied()
}
