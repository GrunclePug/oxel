use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};

use crate::grid::{Grid, Kind, TileDef, TilePos, TileSet};

/// What a digger digs with.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct Tool {
    /// Hardness removed per second.
    pub power: f64,
    /// The hardest tier it digs at full power.
    pub tier: u32,
    /// The share of its power it keeps one tier higher, 0 for none. Beyond
    /// that it does nothing.
    pub weak: f64,
}

impl Tool {
    /// Hardness this tool removes per second from `tile`.
    pub fn speed(self, tile: &TileDef) -> f64 {
        match tile.tier.saturating_sub(self.tier) {
            0 => self.power,
            1 => self.power * self.weak,
            _ => 0.0,
        }
    }
}

/// How far through a tile someone has dug.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct Cut {
    /// Hardness removed so far.
    pub done: f64,
    /// The tick it was last dug at.
    pub tick: u64,
}

/// What one tick of digging did.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Dig {
    /// There is nothing to dig there.
    Nothing,
    /// The tool is too weak for the tile.
    TooHard,
    /// The tile is this far gone, from 0 to 1.
    Cut(f64),
    /// The tile broke and left air. It was of this kind.
    Broke(Kind),
}

/// The half-dug tiles of a world.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Digs {
    cuts: BTreeMap<TilePos, Cut>,
}

impl Digs {
    /// Digs at `pos` for `seconds` and breaks the tile when it is through.
    pub fn dig(
        &mut self,
        grid: &mut Grid,
        set: &TileSet,
        pos: TilePos,
        tool: Tool,
        seconds: f64,
        tick: u64,
    ) -> Dig {
        let Some(cell) = grid.get(pos) else {
            return Dig::Nothing;
        };
        if cell.front == Kind::AIR {
            return Dig::Nothing;
        }
        let def = set.get(cell.front);
        let speed = tool.speed(def);
        if speed <= 0.0 {
            return Dig::TooHard;
        }
        let cut = self.cuts.entry(pos).or_insert(Cut { done: 0.0, tick });
        cut.done += speed * seconds;
        cut.tick = tick;
        // Many small steps must still add up to a whole tile.
        if cut.done < def.hardness - 1e-9 {
            return Dig::Cut(cut.done / def.hardness);
        }
        self.cuts.remove(&pos);
        grid.set_front(pos, Kind::AIR);
        Dig::Broke(cell.front)
    }

    /// Makes tiles whole again that nobody has dug at for `after` ticks. Call
    /// it once a tick, or never to keep every cut.
    pub fn heal(&mut self, tick: u64, after: u64) {
        self.cuts
            .retain(|_, cut| tick.saturating_sub(cut.tick) < after);
    }

    /// Every half-dug tile and how far gone it is, from 0 to 1.
    pub fn iter<'a>(
        &'a self,
        grid: &'a Grid,
        set: &'a TileSet,
    ) -> impl Iterator<Item = (TilePos, f64)> + 'a {
        self.cuts.iter().filter_map(|(&pos, cut)| {
            let cell = grid.get(pos)?;
            Some((pos, (cut.done / set.get(cell.front).hardness).min(1.0)))
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::grid::Shape;
    use crate::grid::tests::world;

    fn set() -> TileSet {
        let def = |name: &str, shape, hardness, tier| TileDef {
            name: name.into(),
            shape,
            hardness,
            tier,
            glow: [0.0; 3],
        };
        TileSet::new(vec![
            def("air", Shape::Open, 1.0, 0),
            def("rock", Shape::Solid, 2.0, 1),
        ])
        .unwrap()
    }

    /// Ticks until the tile breaks, or what stopped it.
    fn ticks(tool: Tool) -> Result<u64, Dig> {
        let (set, mut grid) = (set(), world(&["#"]));
        let mut digs = Digs::default();
        for tick in 1..10_000 {
            match digs.dig(&mut grid, &set, TilePos::new(0, 0), tool, 1.0 / 60.0, tick) {
                Dig::Cut(_) => {}
                Dig::Broke(Kind(1)) => {
                    assert_eq!(grid.get(TilePos::new(0, 0)).unwrap().front, Kind::AIR);
                    return Ok(tick);
                }
                other => return Err(other),
            }
        }
        Err(Dig::Nothing)
    }

    #[test]
    fn power_and_tier_set_the_time() {
        for (power, tier, want) in [
            (1.0, 1, Ok(120)),
            (4.0, 1, Ok(30)),
            (4.0, 7, Ok(30)),
            (4.0, 0, Ok(150)),
            (1000.0, 1, Ok(1)),
        ] {
            let tool = Tool {
                power,
                tier,
                weak: 0.2,
            };
            assert_eq!(ticks(tool), want, "{power} {tier}");
        }
        let hard = TileDef {
            tier: 2,
            ..set().get(Kind(1)).clone()
        };
        let tool = Tool {
            power: 9.0,
            tier: 0,
            weak: 0.2,
        };
        assert_eq!(tool.speed(&hard), 0.0, "two tiers up");
        let strict = Tool { weak: 0.0, ..tool };
        assert_eq!(ticks(strict), Err(Dig::TooHard));
    }

    #[test]
    fn cuts_heal_when_left_alone() {
        let (set, mut grid) = (set(), world(&["##"]));
        let mut digs = Digs::default();
        let tool = Tool {
            power: 1.0,
            tier: 1,
            weak: 0.0,
        };
        let (a, b) = (TilePos::new(0, 0), TilePos::new(1, 0));
        digs.dig(&mut grid, &set, a, tool, 1.0, 0);
        digs.dig(&mut grid, &set, b, tool, 0.5, 10);
        digs.heal(299, 300);
        assert_eq!(
            digs.iter(&grid, &set).collect::<Vec<_>>(),
            [(a, 0.5), (b, 0.25)]
        );
        digs.heal(300, 300);
        assert_eq!(digs.iter(&grid, &set).collect::<Vec<_>>(), [(b, 0.25)]);
        let outside = TilePos::new(5, 5);
        assert_eq!(
            digs.dig(&mut grid, &set, outside, tool, 1.0, 11),
            Dig::Nothing
        );
    }
}
