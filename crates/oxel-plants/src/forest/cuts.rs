//! What a saw has taken out of a stem, for the forest that owns it and for whoever draws it.

/// One straight cut, in the mesh before yaw and lean. For a point's XZ offset from the centre of
/// the stem (`Bow::at(false, height)`), call its projection on `way` plus half the diameter at
/// `height` s, and that on `[-way[1], way[0]]` t: the bar is at y = height + s * climbs + t * bank.
#[derive(serde::Serialize, serde::Deserialize, Clone, Copy, Debug, Default, PartialEq)]
pub struct Cut {
    /// Where the bar meets the bark, m above the ground line.
    pub height: f64,
    /// The level way in which the bar goes in, of length 1, in X and Z.
    pub way: [f64; 2],
    /// How much it rises for each metre that it goes in.
    pub climbs: f64,
    /// Rise across the bar, per metre along t. Makes a level cut on a leaning stem.
    pub bank: f64,
    /// How far it has come in the direction of s, m, projected onto XZ.
    pub depth: f64,
    /// Holding wood behind a bore, m. Zero opens the cut all the way to the outside.
    pub strap: f64,
    /// On a stem wider than the bar, `[strap, depth]` for t < 0. Two equal limits leave that uncut.
    pub other: Option<[f64; 2]>,
    /// A plunge in progress, `[side, t_at_tip]`: the nose cuts from the entry bark, on the side of
    /// the sign of t, to there, and with `other` only in the entering half.
    pub tip: Option<[f64; 2]>,
    /// Width of the slot measured normal to the plane, m.
    pub kerf: f64,
}

impl Cut {
    /// Extent of the slot at a lateral distance along the bar.
    pub fn limits(&self, t: f64) -> [f64; 2] {
        let [strap, depth] = if t < 0. {
            self.other.unwrap_or([self.strap, self.depth])
        } else {
            [self.strap, self.depth]
        };
        if let Some([side, tip]) = self.tip
            && (self.other.is_none() || (t < 0.) == (side < 0.))
            && side * (t - tip) < 0.
        {
            return [depth; 2];
        }
        [strap, depth]
    }
}

/// All cuts in one stem that is still in one piece there.
#[derive(serde::Serialize, serde::Deserialize, Clone, Copy, Debug, Default, PartialEq)]
pub struct Cuts {
    /// The lower and upper faces of a notch, or the relief cut of a log alone.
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
