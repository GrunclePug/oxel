//! What things are made of. Each is one file of `assets/things`, with its credits beside it.
use super::model;
use glam::DVec3;
use std::sync::OnceLock;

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
const fn held(matter: Matter, hold: Hold) -> Matter {
    Matter { hold, ..matter }
}

/// A file, and what it is.
pub struct Kind {
    pub name: &'static str,
    pub glb: &'static [u8],
    pub matter: Matter,
    body: OnceLock<Body>,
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
        }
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
            include_bytes!(concat!("../../../assets/things/", $name, ".glb")),
            $matter,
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
pub static WHEEL_STOP: Kind = kind!("wheel_stop", held(CONCRETE, Hold::Fixed));
/// The same with rungs in a slot.
pub static QUAY_LADDER: Kind = kind!("quay_ladder", held(CONCRETE, Hold::Built));
/// Posts of pine in the bed of the lake, with planks across.
pub static JETTY: Kind = kind!("jetty", held(PINE, Hold::Built));
pub static MOORING_POST: Kind = kind!("mooring_post", held(PINE, Hold::Fixed));
/// 60 kg, cast iron and boards.
pub static BENCH: Kind = kind!("bench", held(PINE, Hold::Fixed));
pub static PICNIC_TABLE: Kind = kind!("picnic_table", held(PINE, Hold::Fixed));
/// Split rails on pairs of thin posts, 50 kg to a bay.
pub static FENCE: Kind = kind!(
    "fence",
    Matter {
        density: 420.,
        ..held(PINE, Hold::Fixed)
    }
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
pub static PARKING_SIGN: Kind = kind!("parking_sign", SIGN);
pub static ACCESSIBLE_SIGN: Kind = kind!("accessible_sign", SIGN);
pub static SLIP_SIGN: Kind = kind!("slip_sign", SIGN);
/// What people made.
#[cfg(test)]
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
#[cfg(test)]
pub fn all() -> impl Iterator<Item = &'static Kind> {
    ROCKS.iter().chain(FURNITURE).copied()
}
