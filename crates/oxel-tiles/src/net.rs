use std::collections::BTreeSet;

use serde::{Deserialize, Serialize};

use crate::belts::Way;
use crate::grid::TilePos;

/// Tiles that join up with the ones beside them, such as pipes, ducts or cables.
///
/// It knows nothing about what goes through or what stands at the ends. Ask
/// [`Net::reach`] which part is joined to a tank or a power station.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(transparent)]
pub struct Net {
    tiles: BTreeSet<TilePos>,
}

impl Net {
    /// Lays a piece on a tile. Returns false if there is one.
    pub fn lay(&mut self, pos: TilePos) -> bool {
        self.tiles.insert(pos)
    }

    /// Takes the piece on a tile up. Returns false if there is none.
    pub fn take_up(&mut self, pos: TilePos) -> bool {
        self.tiles.remove(&pos)
    }

    /// Whether there is a piece on a tile.
    pub fn has(&self, pos: TilePos) -> bool {
        self.tiles.contains(&pos)
    }

    /// Every tile with a piece, in order.
    pub fn iter(&self) -> impl ExactSizeIterator<Item = TilePos> {
        self.tiles.iter().copied()
    }

    /// How many pieces there are.
    pub fn len(&self) -> usize {
        self.tiles.len()
    }

    /// Whether there are none.
    pub fn is_empty(&self) -> bool {
        self.tiles.is_empty()
    }

    /// Which of the tiles beside this one have a piece, in the order of
    /// [`Way::ALL`].
    pub fn joints(&self, pos: TilePos) -> [bool; 4] {
        Way::ALL.map(|way| self.has(way.after(pos)))
    }

    /// Everything that is joined to the pieces on these tiles, those included.
    /// Tiles without one don't count.
    pub fn reach(&self, from: impl IntoIterator<Item = TilePos>) -> Self {
        let mut tiles = BTreeSet::new();
        let mut next: Vec<TilePos> = from.into_iter().collect();
        while let Some(pos) = next.pop() {
            if self.has(pos) && tiles.insert(pos) {
                next.extend(Way::ALL.map(|way| way.after(pos)));
            }
        }
        Self { tiles }
    }

    /// The pieces from this one on, either way, up to where it branches. A piece
    /// that joins more than two others is a run of its own.
    pub fn run(&self, pos: TilePos) -> Self {
        let branches = |pos: TilePos| self.joints(pos).into_iter().filter(|&on| on).count() > 2;
        if branches(pos) {
            return [pos].into_iter().collect();
        }
        let plain = self.iter().filter(|&pos| !branches(pos));
        plain.collect::<Self>().reach([pos])
    }
}

impl FromIterator<TilePos> for Net {
    fn from_iter<I: IntoIterator<Item = TilePos>>(tiles: I) -> Self {
        Self {
            tiles: tiles.into_iter().collect(),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn at(x: i32, y: i32) -> TilePos {
        TilePos::new(x, y)
    }

    #[test]
    fn pieces_join_those_beside_them() {
        let mut net = Net::default();
        assert!(net.is_empty());
        for pos in [at(2, 2), at(3, 2), at(2, 3), at(1, 1)] {
            assert!(net.lay(pos));
        }
        assert!(!net.lay(at(2, 2)), "there is one");
        assert_eq!(net.len(), 4);
        // Up, right, down, left.
        assert_eq!(net.joints(at(2, 2)), [false, true, true, false]);
        assert_eq!(net.joints(at(1, 1)), [false; 4], "corners don't join");
        assert!(net.take_up(at(3, 2)) && !net.take_up(at(3, 2)));
        assert_eq!(net.joints(at(2, 2)), [false, false, true, false]);
    }

    #[test]
    fn a_cut_parts_what_is_behind_it() {
        let ring = (0..10).flat_map(|i| [at(i, 0), at(i, 5)]);
        let ring = ring.chain((0..6).flat_map(|i| [at(0, i), at(9, i)]));
        let mut net: Net = ring.chain([at(20, 20)]).collect();
        let whole = net.len() - 1;
        assert_eq!(net.reach([at(0, 0)]).len(), whole);
        assert_eq!(net.reach([at(4, 3)]).len(), 0, "nothing is there");
        assert_eq!(net.reach([at(20, 20), at(20, 21)]).len(), 1);
        // The other way round is still open.
        assert!(net.take_up(at(4, 0)));
        assert!(net.reach([at(0, 0)]).has(at(5, 0)));
        assert!(net.take_up(at(4, 5)));
        let left = net.reach([at(0, 0)]);
        let right = net.reach([at(9, 0)]);
        assert!(!left.has(at(5, 0)) && right.has(at(5, 0)));
        assert_eq!(left.len() + right.len(), whole - 2);
    }

    #[test]
    fn a_run_goes_on_until_it_branches() {
        // Down from the left end, around a corner, and a branch in the middle.
        let line = (0..9).map(|x| at(x, 4)).chain((0..4).map(|y| at(0, y)));
        let branch = (5..8).map(|y| at(5, y));
        let net: Net = line.chain(branch).collect();
        let run = net.run(at(2, 4));
        assert_eq!(run.len(), 9);
        assert!(run.has(at(0, 0)) && run.has(at(4, 4)) && !run.has(at(5, 4)));
        assert_eq!(net.run(at(0, 0)), run);
        assert_eq!(net.run(at(5, 7)).len(), 3);
        assert_eq!(net.run(at(5, 4)).len(), 1, "the branch itself");
        assert!(net.run(at(7, 7)).is_empty(), "nothing is there");
    }

    #[test]
    fn a_save_is_a_list_of_tiles() {
        let net: Net = [at(3, 1), at(1, 2)].into_iter().collect();
        let text = ron::to_string(&net).unwrap();
        assert_eq!(text, "[(x:1,y:2),(x:3,y:1)]");
        assert_eq!(ron::from_str::<Net>(&text).unwrap(), net);
    }
}
