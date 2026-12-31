use glam::DVec2;
use serde::{Deserialize, Serialize};

/// A tile's place in the grid.
#[derive(
    Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize,
)]
pub struct TilePos {
    /// Tiles to the right of the grid's left edge.
    pub x: i32,
    /// Tiles down from the grid's top edge.
    pub y: i32,
}

impl TilePos {
    /// The tile at column `x`, row `y`.
    pub const fn new(x: i32, y: i32) -> Self {
        Self { x, y }
    }

    /// The tile that holds `point`.
    pub fn at(point: DVec2) -> Self {
        // Float to integer casts saturate, which leaves the grid as it should.
        Self::new(point.x.floor() as i32, point.y.floor() as i32)
    }

    /// The tile's middle.
    pub fn center(self) -> DVec2 {
        DVec2::new(f64::from(self.x) + 0.5, f64::from(self.y) + 0.5)
    }

    /// The tile `dx` columns right and `dy` rows down.
    pub const fn offset(self, dx: i32, dy: i32) -> Self {
        Self::new(self.x.saturating_add(dx), self.y.saturating_add(dy))
    }
}

/// What a tile is made of: an index into a [`TileSet`].
#[derive(
    Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize,
)]
pub struct Kind(pub u16);

impl Kind {
    /// Nothing. Always the first entry of a [`TileSet`].
    pub const AIR: Self = Self(0);
}

/// How bodies meet a tile.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum Shape {
    /// Blocks bodies and most light.
    #[default]
    Solid,
    /// Nothing to touch.
    Open,
    /// Holds a body that lands on it and lets everything through from below.
    Platform,
    /// Can be climbed. The top of a ladder holds a body like a platform.
    Ladder,
}

/// One kind of tile.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct TileDef {
    /// Its name, unique in the set.
    pub name: String,
    /// How bodies meet it.
    #[serde(default)]
    pub shape: Shape,
    /// Seconds a tool of power 1 takes to break it.
    #[serde(default = "one")]
    pub hardness: f64,
    /// The tool tier it is meant for (see [`crate::Tool`]).
    #[serde(default)]
    pub tier: u32,
    /// The light it gives off.
    #[serde(default)]
    pub glow: [f32; 3],
}

fn one() -> f64 {
    1.0
}

/// Errors from building a tile set or loading edits.
#[derive(Clone, Debug, PartialEq, Eq, thiserror::Error)]
pub enum TileError {
    /// The first tile isn't open.
    #[error("the first tile must be air, with an Open shape")]
    NoAir,
    /// Two tiles share a name.
    #[error("tile {0:?} is defined twice")]
    Duplicate(String),
    /// A hardness is zero, negative or not finite.
    #[error("tile {0:?} needs a hardness above 0")]
    Hardness(String),
    /// More tiles than a [`Kind`] can number.
    #[error("{0} tiles are more than a set holds")]
    TooMany(usize),
    /// An edit is outside the grid or names an unknown tile.
    #[error("edit at cell {0} doesn't fit this world")]
    Edit(u32),
}

/// Every kind of tile in a game, indexed by [`Kind`].
#[derive(Clone, Debug, PartialEq)]
pub struct TileSet {
    defs: Vec<TileDef>,
}

impl TileSet {
    /// A set from its tiles, air first.
    ///
    /// # Errors
    ///
    /// Returns the first rule the tiles break.
    pub fn new(defs: Vec<TileDef>) -> Result<Self, TileError> {
        if defs.first().is_none_or(|air| air.shape != Shape::Open) {
            return Err(TileError::NoAir);
        }
        if u16::try_from(defs.len()).is_err() {
            return Err(TileError::TooMany(defs.len()));
        }
        for (i, def) in defs.iter().enumerate() {
            if defs[..i].iter().any(|d| d.name == def.name) {
                return Err(TileError::Duplicate(def.name.clone()));
            }
            if !def.hardness.is_finite() || def.hardness <= 0.0 {
                return Err(TileError::Hardness(def.name.clone()));
            }
        }
        Ok(Self { defs })
    }

    /// The tile `kind` stands for.
    ///
    /// # Panics
    ///
    /// If `kind` comes from another set.
    pub fn get(&self, kind: Kind) -> &TileDef {
        &self.defs[usize::from(kind.0)]
    }

    /// The kind called `name`.
    pub fn find(&self, name: &str) -> Option<Kind> {
        let i = self.defs.iter().position(|d| d.name == name)?;
        u16::try_from(i).ok().map(Kind)
    }

    /// Every kind with its definition, in order.
    pub fn iter(&self) -> impl Iterator<Item = (Kind, &TileDef)> {
        (0u16..).map(Kind).zip(&self.defs)
    }

    fn holds(&self, kind: Kind) -> bool {
        usize::from(kind.0) < self.defs.len()
    }
}

/// What one place in the grid holds.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Cell {
    /// The tile bodies meet.
    pub front: Kind,
    /// The wall behind it. Open tiles see the sky unless this has a shape too.
    pub back: Kind,
}

/// A world of tiles, wholly in memory.
///
/// It remembers how it was generated, so a save only needs [`Grid::edits`].
#[derive(Clone, Debug, PartialEq)]
pub struct Grid {
    width: i32,
    height: i32,
    cells: Vec<Cell>,
    made: Vec<Cell>,
}

/// A run of equal cells that differ from the generated world, row by row.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Run {
    /// The first cell, counted along rows from the top left.
    pub at: u32,
    /// How many cells.
    pub len: u32,
    /// What they hold now.
    pub cell: Cell,
}

/// Everything that changed since a world was generated.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Edits(pub Vec<Run>);

impl Grid {
    /// Generates a world by asking `make` for every cell, row by row.
    ///
    /// # Panics
    ///
    /// If a side is 0 or the world has more than `u32::MAX` cells.
    pub fn generate(width: u16, height: u16, mut make: impl FnMut(TilePos) -> Cell) -> Self {
        assert!(width > 0 && height > 0, "a world needs a size");
        let (width, height) = (i32::from(width), i32::from(height));
        let cells: Vec<Cell> = (0..height)
            .flat_map(|y| (0..width).map(move |x| TilePos::new(x, y)))
            .map(&mut make)
            .collect();
        Self {
            width,
            height,
            made: cells.clone(),
            cells,
        }
    }

    /// Columns.
    pub fn width(&self) -> i32 {
        self.width
    }

    /// Rows.
    pub fn height(&self) -> i32 {
        self.height
    }

    fn index(&self, pos: TilePos) -> Option<usize> {
        if pos.x < 0 || pos.y < 0 || pos.x >= self.width || pos.y >= self.height {
            return None;
        }
        // Both factors are below u16::MAX and not negative.
        Some(pos.y as usize * self.width as usize + pos.x as usize)
    }

    /// The cell at `pos`, or `None` outside the world.
    pub fn get(&self, pos: TilePos) -> Option<Cell> {
        self.index(pos).map(|i| self.cells[i])
    }

    /// What was at `pos` when the world was generated, or `None` outside the world.
    pub fn made(&self, pos: TilePos) -> Option<Cell> {
        self.index(pos).map(|i| self.made[i])
    }

    /// Changes the tile at `pos`. Returns false outside the world.
    pub fn set_front(&mut self, pos: TilePos, kind: Kind) -> bool {
        let Some(i) = self.index(pos) else {
            return false;
        };
        self.cells[i].front = kind;
        true
    }

    /// Changes the wall at `pos`. Returns false outside the world.
    pub fn set_back(&mut self, pos: TilePos, kind: Kind) -> bool {
        let Some(i) = self.index(pos) else {
            return false;
        };
        self.cells[i].back = kind;
        true
    }

    /// How bodies meet the tile at `pos`. The world's sides and floor are
    /// solid, and the space above it is open.
    pub fn shape(&self, set: &TileSet, pos: TilePos) -> Shape {
        match self.get(pos) {
            Some(cell) => set.get(cell.front).shape,
            None if pos.y < 0 && (0..self.width).contains(&pos.x) => Shape::Open,
            None => Shape::Solid,
        }
    }

    /// Whether the tile at `pos` blocks bodies.
    pub fn solid(&self, set: &TileSet, pos: TilePos) -> bool {
        self.shape(set, pos) == Shape::Solid
    }

    /// What changed since the world was generated.
    pub fn edits(&self) -> Edits {
        let mut runs: Vec<Run> = Vec::new();
        for (i, (now, made)) in self.cells.iter().zip(&self.made).enumerate() {
            if now == made {
                continue;
            }
            let at = u32::try_from(i).expect("a world has at most u32::MAX cells");
            match runs.last_mut() {
                Some(run) if run.at + run.len == at && run.cell == *now => run.len += 1,
                _ => runs.push(Run {
                    at,
                    len: 1,
                    cell: *now,
                }),
            }
        }
        Edits(runs)
    }

    /// Applies saved edits to a world generated the same way.
    ///
    /// # Errors
    ///
    /// Returns the first run that leaves the world or names a tile `set`
    /// doesn't have, with nothing changed.
    pub fn apply(&mut self, set: &TileSet, edits: &Edits) -> Result<(), TileError> {
        let range = |run: &Run| {
            let from = usize::try_from(run.at).ok()?;
            let to = from.checked_add(usize::try_from(run.len).ok()?)?;
            (to <= self.cells.len()).then_some(from..to)
        };
        let mut ranges = Vec::with_capacity(edits.0.len());
        for run in &edits.0 {
            if !set.holds(run.cell.front) || !set.holds(run.cell.back) {
                return Err(TileError::Edit(run.at));
            }
            ranges.push(range(run).ok_or(TileError::Edit(run.at))?);
        }
        for (range, run) in ranges.into_iter().zip(&edits.0) {
            self.cells[range].fill(run.cell);
        }
        Ok(())
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;

    /// Air, rock, platform `-` and ladder `H`.
    pub fn set() -> TileSet {
        let def = |name: &str, shape| TileDef {
            name: name.into(),
            shape,
            hardness: 1.0,
            tier: 0,
            glow: [0.0; 3],
        };
        TileSet::new(vec![
            def("air", Shape::Open),
            def("rock", Shape::Solid),
            def("platform", Shape::Platform),
            def("ladder", Shape::Ladder),
        ])
        .unwrap()
    }

    /// A world drawn in text: `#` rock, `-` platform, `H` ladder.
    pub fn world(rows: &[&str]) -> Grid {
        let width = u16::try_from(rows[0].len()).unwrap();
        let height = u16::try_from(rows.len()).unwrap();
        Grid::generate(width, height, |p| Cell {
            front: match rows[p.y as usize].as_bytes()[p.x as usize] {
                b'#' => Kind(1),
                b'-' => Kind(2),
                b'H' => Kind(3),
                _ => Kind::AIR,
            },
            back: Kind::AIR,
        })
    }

    #[test]
    fn edges_are_solid_except_the_sky() {
        let (set, grid) = (set(), world(&["..", "##"]));
        for (x, y, solid) in [
            (0, 0, false),
            (0, 1, true),
            (0, -5, false),
            (-1, 0, true),
            (2, 0, true),
            (-1, -5, true),
            (0, 2, true),
        ] {
            assert_eq!(grid.solid(&set, TilePos::new(x, y)), solid, "({x}, {y})");
        }
    }

    #[test]
    fn edits_rebuild_the_world_and_forget_what_was_put_back() {
        let set = set();
        let made = world(&["....", "####", "####"]);
        let mut grid = made.clone();
        for x in 0..3 {
            assert!(grid.set_front(TilePos::new(x, 1), Kind::AIR));
        }
        grid.set_front(TilePos::new(3, 2), Kind(2));
        grid.set_front(TilePos::new(0, 0), Kind(1));
        grid.set_front(TilePos::new(0, 0), Kind::AIR);
        assert!(!grid.set_front(TilePos::new(4, 0), Kind(1)));
        let edits = grid.edits();
        assert_eq!(edits.0.len(), 2, "{edits:?}");

        let text = ron::to_string(&edits).unwrap();
        let mut loaded = made.clone();
        loaded.apply(&set, &ron::from_str(&text).unwrap()).unwrap();
        assert_eq!(loaded, grid);
        assert_eq!(made.edits(), Edits::default());
    }

    #[test]
    fn edits_that_do_not_fit_change_nothing() {
        let set = set();
        let made = world(&["....", "####"]);
        let good = Run {
            at: 0,
            len: 2,
            cell: Cell {
                front: Kind(1),
                back: Kind::AIR,
            },
        };
        let mut unknown = good;
        unknown.cell.front = Kind(9);
        for bad in [
            Run { at: 7, ..good },
            Run {
                at: u32::MAX,
                ..good
            },
            unknown,
        ] {
            let mut grid = made.clone();
            let result = grid.apply(&set, &Edits(vec![good, bad]));
            assert_eq!(result, Err(TileError::Edit(bad.at)));
            assert_eq!(grid, made);
        }
    }

    #[test]
    fn tile_sets_check_their_rules() {
        let air = set().get(Kind::AIR).clone();
        let rock = set().get(Kind(1)).clone();
        assert_eq!(TileSet::new(vec![]), Err(TileError::NoAir));
        assert_eq!(TileSet::new(vec![rock.clone()]), Err(TileError::NoAir));
        assert_eq!(
            TileSet::new(vec![air.clone(), rock.clone(), rock.clone()]),
            Err(TileError::Duplicate("rock".into()))
        );
        let soft = TileDef {
            hardness: 0.0,
            ..rock
        };
        assert_eq!(
            TileSet::new(vec![air, soft]),
            Err(TileError::Hardness("rock".into()))
        );
        assert_eq!(set().find("ladder"), Some(Kind(3)));
        assert_eq!(set().find("gold"), None);
    }
}
