//! The bones of a person, and where they are at a moment. Bones never change
//! their length. Right-handed, y up, the person faces +Z, so the left is +X.
use oxel_ground::Location;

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
    /// All fingers of a hand together, about the knuckles.
    FingersL,
    FingersR,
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
}
pub const JOINTS: usize = 23;

/// Where each joint is in the shape that the mesh was made in: upright, soles on
/// y = 0, arms hanging a little away from the body, palms towards the thighs.
/// Metres, with boots. Every turn is the identity there.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Skeleton {
    pub heads: [[f64; 3]; JOINTS],
}

/// One joint at a moment. A point of the mesh that belongs to it alone is at
/// `at + turn * (point - Skeleton::heads[joint])`.
#[derive(Clone, Copy, Debug, PartialEq)]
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

/// 1.76 m tall without boots, near the median of men and women in Europe and
/// North America, with a 25 mm sole. The mesh in `assets/person.glb` is made
/// around these places: `assets/build/body.py` prints them.
pub const PERSON: Skeleton = {
    let mut heads = [[0.; 3]; JOINTS];
    heads[Joint::Pelvis as usize] = [0., 0.987, -0.002];
    heads[Joint::Spine as usize] = [0., 1.063, -0.026];
    heads[Joint::Chest as usize] = [0., 1.193, -0.024];
    heads[Joint::Neck as usize] = [0., 1.536, 0.012];
    heads[Joint::Head as usize] = [0., 1.635, 0.046];
    let mut side = 0;
    while side < 2 {
        let x = if side == 0 { 1. } else { -1. };
        heads[Joint::ClavicleL as usize + side] = [0.024 * x, 1.460, 0.026];
        heads[Joint::UpperArmL as usize + side] = [0.198 * x, 1.437, 0.014];
        heads[Joint::ForearmL as usize + side] = [0.267 * x, 1.195, 0.010];
        heads[Joint::HandL as usize + side] = [0.311 * x, 0.945, 0.054];
        heads[Joint::FingersL as usize + side] = [0.345 * x, 0.847, 0.068];
        heads[Joint::ThighL as usize + side] = [0.110 * x, 0.967, -0.002];
        heads[Joint::ShinL as usize + side] = [0.114 * x, 0.545, -0.002];
        heads[Joint::FootL as usize + side] = [0.118 * x, 0.099, -0.026];
        heads[Joint::ToesL as usize + side] = [0.124 * x, 0.045, 0.101];
        side += 1;
    }
    Skeleton { heads }
};
