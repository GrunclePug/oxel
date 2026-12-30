//! Hulls from few numbers.
use crate::hull::{Hull, Section};

/// The prismatic models of Fridsma 1969: constant section, rounded bow over
/// the last beam length. All lengths follow from the beam.
pub fn fridsma(beam: f64, slender: f64, deadrise: f64, count: usize) -> Hull {
    let (length, depth) = (slender * beam, 0.625 * beam);
    let rise = deadrise.to_radians().tan();
    Hull::new(length, count, true, move |z| {
        let x = ((z - (length - beam)) / beam).clamp(0., 0.9999);
        let round = (1. - x * x).sqrt();
        let half = 0.5 * beam * round;
        let keel = depth * (1. - round);
        let chine = (keel + half * rise).min(depth);
        Section {
            side: vec![[0., keel], [half, chine], [half, depth]],
            chine: 1,
        }
    })
}

/// Parabolic hull of Wigley: `y = B/2 (1 - (2x/L)^2)(1 - (z/T)^2)`, with
/// straight sides above the water.
pub fn wigley(length: f64, beam: f64, draught: f64, count: usize) -> Hull {
    Hull::new(length, count, false, move |z| {
        let x = 2. * z / length - 1.;
        let half = 0.5 * beam * (1. - x * x).max(0.);
        let mut side: Vec<[f64; 2]> = (0..=8)
            .map(|i| {
                let d = 1. - i as f64 / 8.;
                [half * (1. - d * d), -d * draught]
            })
            .collect();
        side.push([half, draught]);
        Section { side, chine: 8 }
    })
    .round(0.5)
}

/// A box with square ends.
pub fn barge(length: f64, beam: f64, depth: f64, count: usize) -> Hull {
    Hull::new(length, count, true, move |_| Section {
        side: vec![[0., 0.], [0.5 * beam, 0.], [0.5 * beam, depth]],
        chine: 1,
    })
}

/// A hard-chine boat from twelve numbers, metres and degrees.
#[derive(serde::Serialize, serde::Deserialize, Clone, Copy, Debug)]
#[serde(deny_unknown_fields)]
pub struct Workboat {
    pub length: f64,
    /// Across the chines at the widest place, and at the transom over that.
    pub beam: f64,
    pub stern: f64,
    /// Where the bow starts to narrow, over the length, and how full it is:
    /// 0 comes to a point, 1 stays square.
    pub shoulder: f64,
    pub full: f64,
    /// Deadrise at the transom, amidships and at the bow.
    pub deadrise: [f64; 3],
    /// Where the keel starts to rise, and its height at the stem.
    pub forefoot: f64,
    pub stem: f64,
    /// Height of the side and how much wider the sheer is than the chine.
    pub depth: f64,
    pub flare: f64,
}
impl Workboat {
    pub(crate) fn chine_half_width(&self, z: f64) -> f64 {
        let t = (z / self.length).clamp(0., 1.);
        let aft = 1. - (1. - self.stern) * (1. - t / 0.4).max(0.).powi(2);
        let x = ((t - self.shoulder) / (1. - self.shoulder)).clamp(0., 1.);
        let narrow = self.full + (1. - self.full) * (1. - x * x).max(0.).sqrt();
        (0.5 * self.beam * aft * narrow).max(1e-3)
    }

    pub fn section(&self, z: f64) -> Section {
        let half = self.chine_half_width(z);
        let t = (z / self.length).clamp(0., 1.);
        let [a, m, f] = self.deadrise;
        let angle = if t < 0.5 {
            a + (m - a) * t / 0.5
        } else {
            m + (f - m) * ((t - 0.5) / 0.5).powi(2)
        };
        let u = ((t - self.forefoot) / (1. - self.forefoot)).clamp(0., 1.);
        let keel = self.stem * u * u;
        let chine = (keel + half * angle.to_radians().tan()).min(self.depth - 0.05);
        Section {
            side: vec![[0., keel], [half, chine], [half + self.flare, self.depth]],
            chine: 1,
        }
    }
    pub fn hull(&self, count: usize) -> Hull {
        let shape = *self;
        Hull::new(self.length, count, true, move |z| shape.section(z))
    }
}

/// A displacement ship from length, beam, draught and block coefficient. The
/// waterline is a superellipse, fuller for a higher block, with flat bottom
/// and round bilge. `cut` is where the keel starts to rise towards the stern.
pub fn ship(length: f64, beam: f64, draught: f64, block: f64, cut: f64, count: usize) -> Hull {
    // Mean of 1 - |x|^p is p/(p+1); the midship section takes the rest.
    let middle = (0.9 + 0.1 * block).min(0.995);
    let full = (block / middle).min(0.95);
    let p = full / (1. - full);
    Hull::new(length, count, false, move |z| {
        let x = 2. * z / length - 1.;
        let half = (0.5 * beam * (1. - x.abs().powf(p))).max(1e-3 * beam);
        let keel = if z < cut {
            0.8 * draught * (1. - z / cut).powi(2)
        } else {
            0.
        } - draught;
        let bilge = (1. - middle) * 4. * draught;
        Section {
            side: vec![
                [0., keel],
                [0.85 * half, keel],
                [half, keel + bilge],
                [half, 0.4 * draught],
            ],
            chine: 1,
        }
    })
    .round(0.5)
}
