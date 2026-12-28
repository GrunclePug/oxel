//! The mean colour of a wood seen from above, for mountains too far away for trees.
use super::surface;
use crate::species::Species;

/// Mean colour of what each page of [`LEAVES`](super::pictures::LEAVES) shows, linear light:
/// of its twigs in leaf and of its bare ones. A test measures the pictures again.
pub(super) const MEANS: [(&str, [[f32; 3]; 2]); 6] = [
    ("birch", [[0.132, 0.189, 0.034], [0.104, 0.052, 0.023]]),
    ("spruce", [[0.056, 0.075, 0.023], [0.180, 0.098, 0.041]]),
    ("pine", [[0.096, 0.116, 0.054], [0.245, 0.123, 0.053]]),
    ("oak", [[0.106, 0.159, 0.033], [0.178, 0.109, 0.053]]),
    ("hazel", [[0.132, 0.190, 0.043], [0.189, 0.136, 0.057]]),
    ("palm", [[0.116, 0.180, 0.032], [0.116, 0.180, 0.032]]),
];
/// What shows through between crowns: litter and moss in deep shade.
const FLOOR: [f32; 3] = [0.018, 0.017, 0.009];
/// Leaves shade one another, so a crown sends back this share of what a leaf in the sun does.
/// Set so that woods of spruce have a visible albedo near 0.03 and those of birch near 0.06,
/// numbers from memory and not from a paper that was read.
const SHADED: f32 = 0.5;

impl Species {
    /// Light that a closed wood of it sends back upwards, over what falls on it, linear red,
    /// green and blue. In winter broadleaves are bare. Snow is not in it.
    pub fn from_above(&self, winter: bool) -> [f32; 3] {
        let bare = winter && matches!(self.shape, "birch" | "oak" | "hazel");
        let [leafy, twigs] = MEANS
            .iter()
            .find(|m| m.0 == self.shape)
            .unwrap_or_else(|| panic!("no colour of {} is known", self.shape))
            .1;
        let (own, dye) = if bare {
            (twigs, surface::twigs(self.shape))
        } else {
            (leafy, surface::of(self.shape, 20., false)[2])
        };
        // Share of the view from above that ends on its twigs.
        let covers = if bare { 0.45 } else { 0.88 };
        [0, 1, 2].map(|k| {
            let crown = own[k] * 0.5 * (dye.low[k] + dye.high[k]) * SHADED;
            covers * crown + (1. - covers) * FLOOR[k]
        })
    }
}
