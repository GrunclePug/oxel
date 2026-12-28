//! The rings are measured and filtered once, in tools/vehicles/treads.py.
//! A fitted tyre and a replacement have the same width and radius. They
//! need not have the same cuts, pitch, depth or open volume.
use super::{N, Tyre, TyreKind};
use crate::build::TreadDesign;

pub(super) struct Cuts {
    pub rubber: &'static [u8; N],
    pub height: f64,
    pub pitches: usize,
    open: f64,
}

impl Cuts {
    const fn new(rubber: &'static [u8; N], height: f64, pitches: usize) -> Self {
        let mut void = 0_u32;
        let mut i = 0;
        while i < N {
            void += 255 - rubber[i] as u32;
            i += 1;
        }
        Self {
            rubber,
            height,
            pitches,
            open: void as f64 / (255 * N) as f64,
        }
    }
}

macro_rules! cuts {
    ($file:literal, $millimetres:literal, $pitches:literal) => {{
        static RING: Cuts = Cuts::new(
            include_bytes!(concat!("../../../data/tyre/", $file, ".bin")),
            $millimetres * 0.001,
            $pitches,
        );
        &RING
    }};
}

impl Tyre {
    pub(super) fn cuts(&self, kind: TyreKind) -> &'static Cuts {
        use TreadDesign::*;
        // AllTerrain is the lab's stock fitment. On the replacement
        // trail tyre keep the spacing close to 100 mm as the rim grows.
        match kind {
            TyreKind::Highway => cuts!("highway", 4., 64),
            TyreKind::Mud => cuts!("mud", 28., 18),
            TyreKind::Chains => cuts!("chains", 12., 14),
            TyreKind::OffRoad => match self.design {
                Pickup => cuts!("off-road-28", 18., 28),
                AdventureFront | AdventureRear => cuts!("off-road-22", 13., 22),
                BuggyFront => cuts!("off-road-26", 20., 26),
                BuggyRear => cuts!("off-road-30", 22., 30),
                Cargo => cuts!("off-road-34", 24., 34),
                Rally | Sedan | Trailer => cuts!("off-road-20", 12., 20),
            },
            TyreKind::AllTerrain => match self.design {
                Pickup => cuts!("all-terrain", 10., 28),
                AdventureFront => cuts!("moto-front", 9., 40),
                AdventureRear => cuts!("moto-rear", 9., 40),
                BuggyFront => cuts!("buggy-front", 24., 20),
                BuggyRear => cuts!("buggy-rear", 26., 20),
                Cargo => cuts!("cargo", 30., 20),
                Rally => cuts!("rally", 12., 34),
                Sedan => cuts!("sedan", 5., 54),
                Trailer => cuts!("trailer", 7., 72),
            },
        }
    }

    /// Height of a lug in metres and share of the tread volume open to
    /// water or soil. Both are properties of the mounted rubber.
    pub fn tread(&self, kind: TyreKind) -> (f64, f64) {
        let cuts = self.cuts(kind);
        (cuts.height, cuts.open)
    }
}

impl TyreKind {
    /// Lug height and open fraction of this option on the pickup.
    pub fn tread(self) -> (f64, f64) {
        crate::fleet::pickup::TYRE.tread(self)
    }
}
