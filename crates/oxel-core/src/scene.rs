//! Translate the authored scene grid to the flat chart of a cube world.
//! Asset files use (east, up, north). Cube addresses put height last.
use glam::DVec3;
use oxel_asset::SceneData;
use oxel_chunks::{Address, CubeSource};
use serde::{Deserialize, Serialize};
use std::error::Error;

/// Side of a level-zero cell in the existing scene assets, in metres.
/// This scale belongs to the content, not the cube store.
pub const EDGE: f64 = 64.0;

/// Stable identity of a placement on a global square grid. The game chooses
/// the kind and cell size. Cell coordinates are independent of chunk residency.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
pub struct CellKey<K> {
    /// The kind placed in this cell.
    pub kind: K,
    /// Global cell column.
    pub x: i64,
    /// Global cell row.
    pub z: i64,
}

/// Address of the scene whose minimum corner has these grid indices.
pub const fn address(x: i32, y: i32, z: i32) -> Address {
    Address::flat(0, [x as i128, z as i128, y as i128])
}

/// Coordinates for an authored asset, if this is a cell of its grid.
pub fn indices(at: Address) -> Option<[i32; 3]> {
    if at.face().is_some() || at.level() != 0 {
        return None;
    }
    let [x, z, y] = at.ijh();
    Some([x.try_into().ok()?, y.try_into().ok()?, z.try_into().ok()?])
}

/// Scene coordinates in the order used by terrain dumps.
pub fn dump_positions(cells: impl Iterator<Item = Address>) -> impl Serialize {
    #[derive(Serialize)]
    struct Position {
        x: i128,
        y: i128,
        z: i128,
    }
    cells
        .map(|at| {
            let [x, z, y] = at.ijh();
            Position { x, y, z }
        })
        .collect::<Vec<_>>()
}

/// The level-zero cell containing a point in the scene.
pub fn containing(pos: DVec3) -> Option<Address> {
    Some(address(cell(pos.x)?, cell(pos.y)?, cell(pos.z)?))
}

/// Each subdivision halves the edge along all three axes.
pub fn edge(at: Address) -> f64 {
    libm::ldexp(EDGE, -i32::from(at.level()))
}

/// Minimum corner of a cube in the scene's chart.
pub fn origin(at: Address) -> DVec3 {
    let [x, z, y] = at.ijh();
    DVec3::new(x as f64, y as f64, z as f64) * edge(at)
}

fn cell(v: f64) -> Option<i32> {
    let c = libm::floor(v / EDGE);
    let in_range = c >= f64::from(i32::MIN) && c <= f64::from(i32::MAX);
    // `c` is a whole number within i32's range here, so the cast is exact.
    in_range.then_some(c as i32)
}

/// A source of scene chunks from a game's built assets: each chunk
/// is the scene that fills it, or `None` where there's no scene.
pub struct SceneSource {
    scenes: Vec<SceneData>,
}

impl SceneSource {
    /// A source over `scenes`, at most one per chunk (the asset build checks that).
    pub fn new(scenes: Vec<SceneData>) -> Self {
        Self { scenes }
    }
}

impl CubeSource<Option<SceneData>> for SceneSource {
    fn load(&mut self, coord: Address) -> Result<Option<SceneData>, Box<dyn Error + Send + Sync>> {
        let Some(key) = indices(coord) else {
            return Ok(None);
        };
        Ok(self.scenes.iter().find(|s| s.chunk == key).cloned())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn scene_indices_put_height_last_and_reject_other_charts() {
        let at = address(-2, 7, 5);
        assert_eq!(at.ijh(), [-2, 5, 7]);
        assert_eq!(indices(at), Some([-2, 7, 5]));
        assert_eq!(indices(at.child(0).unwrap()), None);
        assert_eq!(indices(Address::planet(0, 0, [0; 3]).unwrap()), None);
        assert_eq!(indices(Address::flat(0, [i128::MAX; 3])), None);
    }
    #[test]
    fn containing_floors_toward_negative() {
        let cases = [
            (DVec3::new(0.0, 0.0, 0.0), Some(address(0, 0, 0))),
            (DVec3::new(63.9, -0.1, 64.0), Some(address(0, -1, 1))),
            (DVec3::new(-64.0, -64.1, 1e6), Some(address(-1, -2, 15625))),
            (DVec3::new(f64::NAN, 0.0, 0.0), None),
            (DVec3::new(1e300, 0.0, 0.0), None),
        ];
        for (pos, want) in cases {
            assert_eq!(containing(pos), want, "{pos}");
        }
    }
}
