//! The bones of a person, and where they are at a moment. Bones never change
//! their length. Right-handed, y up, the person faces +Z, so the left is +X.
use oxel_ground::Location;
pub use oxel_systems::person::Stature;
use oxel_systems::person::{ANKLE, BALL, HIP, KNEE, PELVIS};

/// Parents come before their children.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(usize)]
pub enum Joint {
    /// Between the hips.
    Pelvis,
    Spine,
    Chest,
    Neck,
    Head,
    ClavicleL,
    ClavicleR,
    UpperArmL,
    UpperArmR,
    ForearmL,
    ForearmR,
    HandL,
    HandR,
    ThighL,
    ThighR,
    ShinL,
    ShinR,
    /// About the ankle. The sole is flat on the ground while its turn is level.
    FootL,
    FootR,
    /// About the ball of the foot.
    ToesL,
    ToesR,
    /// The three joints of each finger from the hand to the tip, see [`finger`](Self::finger).
    Thumb1L,
    Thumb1R,
    Thumb2L,
    Thumb2R,
    Thumb3L,
    Thumb3R,
    Index1L,
    Index1R,
    Index2L,
    Index2R,
    Index3L,
    Index3R,
    Middle1L,
    Middle1R,
    Middle2L,
    Middle2R,
    Middle3L,
    Middle3R,
    Ring1L,
    Ring1R,
    Ring2L,
    Ring2R,
    Ring3L,
    Ring3R,
    Little1L,
    Little1R,
    Little2L,
    Little2R,
    Little3L,
    Little3R,
}
pub const JOINTS: usize = 51;

/// Thumb, index, middle, ring and little finger.
pub const FINGERS: usize = 5;

/// Pivots with independent mass, from the pelvis through the two boots.
/// The toes and fingers follow the boot or hand when seen from a distance.
pub const MAJOR_JOINTS: usize = Joint::ToesL as usize;

impl Joint {
    /// Joint `k` of 3 of a finger, counted from the thumb, of the left hand or the right.
    pub const fn finger(finger: usize, k: usize, right: bool) -> Self {
        use Joint::*;
        const ALL: [[[Joint; 2]; 3]; FINGERS] = [
            [[Thumb1L, Thumb1R], [Thumb2L, Thumb2R], [Thumb3L, Thumb3R]],
            [[Index1L, Index1R], [Index2L, Index2R], [Index3L, Index3R]],
            [
                [Middle1L, Middle1R],
                [Middle2L, Middle2R],
                [Middle3L, Middle3R],
            ],
            [[Ring1L, Ring1R], [Ring2L, Ring2R], [Ring3L, Ring3R]],
            [
                [Little1L, Little1R],
                [Little2L, Little2R],
                [Little3L, Little3R],
            ],
        ];
        ALL[finger][k][right as usize]
    }
}

/// What each joint hangs on. The pelvis hangs on nothing.
pub const PARENTS: [Option<Joint>; JOINTS] = {
    use Joint::*;
    let mut all = [None; JOINTS];
    all[Spine as usize] = Some(Pelvis);
    all[Chest as usize] = Some(Spine);
    all[Neck as usize] = Some(Chest);
    all[Head as usize] = Some(Neck);
    all[ClavicleL as usize] = Some(Chest);
    all[ClavicleR as usize] = Some(Chest);
    all[UpperArmL as usize] = Some(ClavicleL);
    all[UpperArmR as usize] = Some(ClavicleR);
    all[ForearmL as usize] = Some(UpperArmL);
    all[ForearmR as usize] = Some(UpperArmR);
    all[HandL as usize] = Some(ForearmL);
    all[HandR as usize] = Some(ForearmR);
    all[ThighL as usize] = Some(Pelvis);
    all[ThighR as usize] = Some(Pelvis);
    all[ShinL as usize] = Some(ThighL);
    all[ShinR as usize] = Some(ThighR);
    all[FootL as usize] = Some(ShinL);
    all[FootR as usize] = Some(ShinR);
    all[ToesL as usize] = Some(FootL);
    all[ToesR as usize] = Some(FootR);
    let mut finger = 0;
    while finger < FINGERS {
        let mut side = 0;
        while side < 2 {
            let mut parent = if side == 0 { HandL } else { HandR };
            let mut k = 0;
            while k < 3 {
                let joint = Joint::finger(finger, k, side == 1);
                all[joint as usize] = Some(parent);
                parent = joint;
                k += 1;
            }
            side += 1;
        }
        finger += 1;
    }
    all
};

/// Where each joint is in the shape that the mesh was made in: upright, soles on
/// y = 0, arms hanging a little away from the body, palms towards the thighs.
/// Metres, with boots. Every turn is the identity there.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Skeleton {
    pub heads: [[f64; 3]; JOINTS],
}

impl Skeleton {
    /// Fit the bones to the person's height. Footwear keeps its size,
    /// so the lower leg grows from the ankle and the toes follow it.
    pub fn fitted(&self, joint: usize, scale: f64) -> [f64; 3] {
        let at = self.heads[joint];
        if scale == 1. {
            return at;
        }
        let toes = (Joint::ToesL as usize..=Joint::ToesR as usize).contains(&joint);
        let pivot = if toes { self.heads[joint - 2] } else { at };
        [
            at[0] + (scale - 1.) * pivot[0],
            at[1] + (scale - 1.) * (pivot[1] - ANKLE[1]),
            at[2] + (scale - 1.) * pivot[2],
        ]
    }
}

/// One joint at a moment. A point of the mesh that belongs to it alone is at
/// `at + turn * (point - Skeleton::heads[joint])`.
#[derive(serde::Serialize, serde::Deserialize, Clone, Copy, Debug, PartialEq)]
pub struct Placed {
    /// Metres from [`Pose::place`].
    pub at: [f64; 3],
    /// Local to world, [x, y, z, w].
    pub turn: [f64; 4],
}

/// A whole person at a moment, ready to draw.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Pose {
    pub place: Location,
    pub joints: [Placed; JOINTS],
}

/// The joints of the fingers of the left hand, from the thumb to the little one.
const HAND: [[[f64; 3]; 3]; FINGERS] = [
    [
        [0.328, 0.878, 0.072],
        [0.328, 0.840, 0.110],
        [0.327, 0.807, 0.139],
    ],
    [
        [0.360, 0.800, 0.086],
        [0.348, 0.757, 0.093],
        [0.340, 0.730, 0.098],
    ],
    [
        [0.358, 0.797, 0.063],
        [0.350, 0.750, 0.066],
        [0.339, 0.719, 0.069],
    ],
    [
        [0.351, 0.801, 0.043],
        [0.343, 0.761, 0.039],
        [0.338, 0.732, 0.036],
    ],
    [
        [0.340, 0.811, 0.024],
        [0.334, 0.773, 0.017],
        [0.325, 0.751, 0.013],
    ],
];

/// 1.76 m tall without boots, near the median of men and women in Europe and
/// North America, with a 25 mm sole. The mesh in `assets/person.glb` is made
/// around these places: `assets/build/body.py` prints them.
pub const PERSON: Skeleton = {
    let mut heads = [[0.; 3]; JOINTS];
    heads[Joint::Pelvis as usize] = PELVIS;
    heads[Joint::Spine as usize] = [0., 1.063, -0.026];
    heads[Joint::Chest as usize] = [0., 1.193, -0.024];
    heads[Joint::Neck as usize] = [0., 1.536, 0.012];
    heads[Joint::Head as usize] = [0., 1.635, 0.046];
    let mut side = 0;
    while side < 2 {
        let x = if side == 0 { 1. } else { -1. };
        heads[Joint::ClavicleL as usize + side] = [0.024 * x, 1.460, 0.026];
        heads[Joint::UpperArmL as usize + side] = [0.198 * x, 1.437, 0.014];
        heads[Joint::ForearmL as usize + side] = [0.283 * x, 1.139, 0.009];
        heads[Joint::HandL as usize + side] = [0.327 * x, 0.890, 0.053];
        let mut finger = 0;
        while finger < FINGERS {
            let mut k = 0;
            while k < 3 {
                let [out, up, ahead] = HAND[finger][k];
                heads[Joint::finger(finger, k, side == 1) as usize] = [out * x, up, ahead];
                k += 1;
            }
            finger += 1;
        }
        let leg = [HIP, KNEE, ANKLE, BALL];
        let mut j = 0;
        while j < leg.len() {
            let [across, up, ahead] = leg[j];
            heads[Joint::ThighL as usize + 2 * j + side] = [across * x, up, ahead];
            j += 1;
        }
        side += 1;
    }
    Skeleton { heads }
};
