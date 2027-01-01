//! What a saw has taken out of a stem. The forest owns it and lets it grow as the bar goes in.
//! Whoever draws the stem cuts its wood along the same planes, so that what one sees is what
//! holds the tree.

/// One straight cut. Its frame is that of the stem at that place: up along the stem, and the
/// other two axes as the tree has them where it grew.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Cut {
    /// Where the bar meets the bark, m above the ground line.
    pub height: f64,
    /// The level way in which the bar goes in, of length 1, in X and Z.
    pub way: [f64; 2],
    /// How much it rises for each metre that it goes in.
    pub climbs: f64,
    /// How far it has come from the bark on that side, m.
    pub depth: f64,
    /// How wide the slot is, m.
    pub kerf: f64,
}

/// All cuts in one stem that is still in one piece there.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Cuts {
    /// The two cuts of the notch on the side to which it falls, the lower one first.
    pub notch: [Option<Cut>; 2],
    /// Whether the wedge between them has dropped out.
    pub open: bool,
    /// The cut from behind. What is left between it and the notch is the hinge.
    pub back: Option<Cut>,
}

impl Cuts {
    pub fn is_empty(&self) -> bool {
        self.back.is_none() && self.notch == [None; 2]
    }
}
