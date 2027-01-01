//! What a tree looks like. The simulation owns height, thickness, lean, bend and what
//! broke, and a shape fills in the rest: `grow` the limbs of the species, `mesh` the
//! triangles on them.
mod above;
mod array;
mod broken;
mod crown;
mod foliage;
mod frond;
mod grow;
mod mesh;
pub mod pictures;
mod plate;
mod section;
mod shoot;
mod stand;
mod surface;
#[cfg(test)]
mod tests;
pub use broken::{bit, fibre, is_foot, sawn, splinters, wound};
pub use foliage::Tuft;
pub use frond::{Bracken, Frond, FrondAge, Pinnule, StalkPoint, bracken};
pub use mesh::{Detail, Dress, Part, ROOT, SECOND, TreeModel, Vertex, mesh, mesh_with_tufts};
pub use plate::{Plate, plate, root};
pub(crate) use section::structural;
pub use section::{EndGrain, Timber};
pub use shoot::{Needle, PineShoot, Shoot, shoot};
pub use stand::Stand;
pub(crate) use stand::{hash, smooth};
pub use surface::{Material, Surface};

use crate::{
    Tree,
    math::{DQuat, DVec3},
};
pub(crate) const RIB_STEPS: usize = 6;

#[derive(Clone, Debug)]
pub(crate) struct Rib {
    pub hangs: f64,
    pub long: f64,
    pub points: [DVec3; RIB_STEPS + 1],
}
impl Rib {
    pub fn scale(&self) -> f64 {
        (self.long / 5.).clamp(0.15, 1.)
    }
}
/// The same centreline, stem curvature and size as the rendered fronds,
/// in the axes in which the stem grew.
pub(crate) fn ribs(tree: &Tree, look: u32, turn: DQuat) -> Vec<Rib> {
    let (form, look) = tree.palm_form(look);
    let across = tree.dbh / form.dbh;
    let size = DVec3::new(across, tree.height / form.height, across);
    let stand = Stand::new(&form, look);
    let blade = |s: grow::Sprig| {
        let line = foliage::arch(s.foot.to_array(), s.out.to_array(), s.long, RIB_STEPS);
        let points = std::array::from_fn(|i| turn * (size * DVec3::from_array(line[i].0)));
        Rib {
            hangs: s.foot.y * size.y,
            long: s.long,
            points,
        }
    };
    grow::grow(&stand, 0.)
        .sprigs
        .into_iter()
        .map(blade)
        .collect()
}
