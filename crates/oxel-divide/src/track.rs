//! The track of Divide. It lies on the surveyed land: a low crown between shallow
//! ditches, as roads through forests are graded. Far from the ford nobody grades it, and
//! two wheel tracks lead on over the hills.
use super::{
    lattice::{mix, smooth},
    survey::cubic,
};
use oxel_ground::{CELL, systems::params};

params! {
    /// How the track of Divide is built.
    #[derive(Clone, Copy, Debug, PartialEq)]
    pub struct Track {
        /// From the middle to where the shoulder begins.
        pub half: f64 = 1.92, "half width" [1.5..=4., "m"];
        /// The middle lies this much higher than the edges, so that rain runs off.
        pub crown: f64 = 0.06, "crown" [0.0..=0.2, "m"];
        /// How far wheels have pressed their paths into it.
        pub worn: f64 = 0.082, "wheel paths" [0.0..=0.15, "m"];
        /// From the edge down to the bottom of the ditch beside it, at most.
        pub ditch: f64 = 0.38, "ditch" [0.0..=0.8, "m"];
        /// Metres down for one outwards, from the edge into the ditch.
        pub verge: f64 = 0.3, "verge" [0.1..=0.7, ""];
        /// Metres up for one outwards, from the ditch to the land. It begins flat.
        pub slope: f64 = 0.24, "bank" [0.1..=0.7, ""];
        /// From the middle to the middle of each wheel path.
        pub gauge: f64 = 0.84, "wheels from the middle" [0.6..=1.2, "m"];
        /// From there to where the path of a wheel ends.
        pub path: f64 = 0.36, "wheel path" [0.15..=0.5, "m"];
        /// Nobody drives quite straight. So far the middle leaves its line.
        pub sways: f64 = 0.27, "sways" [0.0..=0.6, "m"];
        /// How quickly it goes from side to side along the way.
        pub winds: f64 = 0.17, "winds" [0.05..=0.3, "rad/m"];
        /// The edge is rounded off from so far within.
        pub round: f64 = 0.3, "edge rounded" [0.1..=0.6, "m"];
        /// Outwards the ditch begins behind so much of the edge.
        pub lip: f64 = 0.2, "lip" [0.05..=0.3, "m"];
        /// Coarser gravel lies along the edge up to so far away.
        pub shoulder: f64 = 0.9, "shoulder" [0.3..=2., "m"];
        /// How much deeper the wheels have gone where nobody grades the track.
        pub wild: f64 = 1., "wheel tracks in the land" [1.0..=4., ""];
        /// Share of the soil beside it that lies on it between the wheel paths.
        pub soiled: f64 = 0.3, "soil on the track" [0.0..=1., ""];
        /// Behind the edge the land has its own shape again.
        pub reach: f64 = 11., "reach" [6.0..=20., "m"];
        /// Metres from the ford along the valley up to which it is graded.
        pub graded: f64 = 75., "graded for" [40.0..=250., "m"];
        /// Over so many metres the ditches give way to two wheel tracks, and at the far
        /// end those to the land.
        pub fades: f64 = 60., "fades over" [20.0..=120., "m"];
    }
}

/// Metres of Z between two posts of the line, which `data/route.py` laid out.
const STEP: usize = 8;
const POSTS: usize = 73;
/// Z of the place where the pickup starts, in the middle of the track.
const START: i32 = -4;
const LINE: &[u8; 8 * POSTS] = include_bytes!("../data/route.bin");

/// X of the middle and its height, with how both change along Z.
fn line(z: f64) -> Option<[(f64, f64); 2]> {
    let at = z / STEP as f64 + (POSTS / 2) as f64;
    if !(1. ..(POSTS - 2) as f64).contains(&at) {
        return None;
    }
    let i = at as usize;
    let post = |k: usize, lane: usize| {
        let b = 8 * (i - 1 + k) + 4 * lane;
        f64::from(f32::from_le_bytes(std::array::from_fn(|n| LINE[b + n])))
    };
    Some([0, 1].map(|lane| {
        let (v, rise) = cubic(std::array::from_fn(|k| post(k, lane)), at - i as f64);
        (v, rise / STEP as f64)
    }))
}

/// X of the middle, how it changes along Z, and the height of the edges there.
pub fn middle(track: &Track, z: f64) -> Option<(f64, f64, f64)> {
    let [(x, lean), (grade, _)] = line(z)?;
    let sway = (track.winds * (z - f64::from(START))).sin();
    Some((x + track.sways * sway, lean, grade))
}

/// The least of two heights, or the greatest, rounded off over `k` metres.
pub fn least(a: f64, b: f64, k: f64) -> f64 {
    let h = (1. - (a - b).abs() / k.max(CELL * CELL)).max(0.);
    a.min(b) - 0.25 * k * h * h
}
pub fn most(a: f64, b: f64, k: f64) -> f64 {
    -least(-a, -b, k)
}

/// The track at one place.
#[derive(Clone, Copy)]
pub struct Way {
    /// Metres beyond the edge, less than none on the track.
    pub edge: f64,
    /// Share of the graded track, of its wheel paths and of its shoulder.
    pub road: f64,
    pub wheels: f64,
    pub shoulder: f64,
    /// Share of the ditch.
    pub ditch: f64,
    /// Share of anything of it.
    pub there: f64,
    pub graded: f64,
    grade: f64,
    middle: f64,
}

impl Way {
    /// `lip` is how far the edge has crumbled there, in metres.
    pub fn new(track: &Track, [x, z]: [f64; 2], lip: f64) -> Option<Self> {
        // The nearest place on the line has another Z where it runs aslant.
        let foot = |at: f64| {
            let (middle, lean, _) = middle(track, at)?;
            Some(at + ((x - middle) * lean + z - at) / (1. + lean * lean))
        };
        let (centre, lean, _) = middle(track, z)?;
        if (x - centre).abs() > 2. * (track.half + lip + track.reach) * 1_f64.hypot(lean) {
            return None;
        }
        let near = foot(foot(z)?)?;
        let (centre, _, grade) = middle(track, near)?;
        let a = (x - centre).hypot(z - near);
        let edge = a - track.half - lip;
        if edge > track.reach {
            return None;
        }
        let far = z.abs();
        let last = (STEP * (POSTS / 2 - 2)) as f64;
        let graded = 1. - smooth(track.graded, track.graded + track.fades, far);
        let road = graded * (1. - smooth(-track.round, 0.5, edge));
        let bottom = track.ditch / track.verge;
        Some(Self {
            edge,
            road,
            wheels: 1. - smooth(0.1, track.path, (a - track.gauge).abs()),
            shoulder: graded * (1. - smooth(0., track.shoulder, edge.abs())),
            ditch: graded
                * smooth(track.lip, bottom.max(2. * track.lip), edge)
                * (1. - smooth(bottom, 2. * bottom, edge)),
            there: 1. - smooth(last - track.fades, last, far),
            graded,
            grade,
            middle: (1. - (a / track.half).powi(2)).max(0.),
        })
    }
    /// What it makes of land at that height. `ditch` is the share of the full depth that
    /// is dug here.
    pub fn shape(&self, track: &Track, land: f64, ditch: f64) -> f64 {
        const ROUND: f64 = 0.1;
        let out = self.edge.max(0.);
        let depth = track.ditch * ditch;
        let behind = (out - depth / track.verge).max(0.);
        // No bank rises higher than this, and nothing beside the edge falls lower.
        let cut = self.grade - depth + track.slope * behind * behind / (behind + 1.);
        let fill = self.grade - track.verge * out;
        let beside = most(least(land, cut, ROUND), fill, ROUND);
        let top = self.grade + track.crown * self.middle - track.worn * self.wheels;
        let built = mix(beside, top, 1. - smooth(-track.round, track.lip, self.edge));
        let built = mix(
            built,
            land,
            smooth(0.5 * track.reach, track.reach, self.edge),
        );
        // Two wheel tracks in the land as it is.
        let trodden = land - track.wild * track.worn * self.wheels;
        mix(land, mix(trodden, built, self.graded), self.there)
    }
    /// The height of its edges.
    pub fn height(&self) -> f64 {
        self.grade
    }
    /// Share of the ground that wheels keep bare.
    pub fn bare(&self) -> f64 {
        self.there * self.road.max(self.wheels)
    }
}
