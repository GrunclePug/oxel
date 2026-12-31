use glam::DVec2;

use crate::grid::{Grid, Shape, TilePos, TileSet};

/// Light kept per tile of open space, straight and diagonally.
const OPEN: [f32; 2] = [0.92, 0.889];
/// Light kept per solid tile, straight and diagonally.
const SOLID: [f32; 2] = [0.62, 0.509];

/// A light in the world.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Lamp {
    /// Where it is, in tiles.
    pub pos: DVec2,
    /// Its colour and brightness; 1 is daylight.
    pub color: [f32; 3],
}

/// The light over a rectangle of tiles.
///
/// Light spreads from the open sky, glowing tiles and lamps. It fades slowly
/// through open space and quickly through solid tiles.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct LightMap {
    /// The tile at the top left.
    pub origin: TilePos,
    /// Columns.
    pub width: usize,
    /// Rows.
    pub height: usize,
    /// Red, green and blue per tile, row by row.
    pub values: Vec<[f32; 3]>,
    solid: Vec<bool>,
}

impl LightMap {
    /// Tiles beyond the visible ones to include, so that lights just outside
    /// the view still reach into it.
    pub const MARGIN: i32 = 24;

    /// Lights the `width` by `height` tiles from `origin`, replacing what was here.
    #[expect(clippy::too_many_arguments, reason = "one call per frame")]
    pub fn compute(
        &mut self,
        grid: &Grid,
        set: &TileSet,
        origin: TilePos,
        width: usize,
        height: usize,
        sky: [f32; 3],
        lamps: &[Lamp],
    ) {
        (self.origin, self.width, self.height) = (origin, width, height);
        self.values.clear();
        self.solid.clear();
        let (mut x, mut y) = (0, 0);
        for _ in 0..width * height {
            let pos = origin.offset(x, y);
            let (solid, light) = match grid.get(pos) {
                Some(cell) => {
                    let def = set.get(cell.front);
                    let solid = def.shape == Shape::Solid;
                    let open = !solid && set.get(cell.back).shape == Shape::Open;
                    (
                        solid,
                        if open {
                            brighter(sky, def.glow)
                        } else {
                            def.glow
                        },
                    )
                }
                None if pos.y < 0 => (false, sky),
                None => (true, [0.0; 3]),
            };
            self.solid.push(solid);
            self.values.push(light);
            x += 1;
            if x as usize == width {
                (x, y) = (0, y + 1);
            }
        }
        for lamp in lamps {
            self.add(lamp);
        }
        // Two rounds carry light around the corners a dug tunnel has.
        for _ in 0..2 {
            self.sweep(false);
            self.sweep(true);
        }
    }

    /// The light at a tile, or none outside the map.
    pub fn get(&self, pos: TilePos) -> Option<[f32; 3]> {
        self.index(pos).map(|i| self.values[i])
    }

    fn index(&self, pos: TilePos) -> Option<usize> {
        let x = usize::try_from(pos.x.checked_sub(self.origin.x)?).ok()?;
        let y = usize::try_from(pos.y.checked_sub(self.origin.y)?).ok()?;
        (x < self.width && y < self.height).then_some(y * self.width + x)
    }

    /// Lights the four tiles around a lamp by their distance, so a moving lamp
    /// brightens the next tile gradually.
    fn add(&mut self, lamp: &Lamp) {
        let corner = TilePos::at(lamp.pos - DVec2::splat(0.5));
        for (dx, dy) in [(0, 0), (1, 0), (0, 1), (1, 1)] {
            let pos = corner.offset(dx, dy);
            let Some(i) = self.index(pos) else {
                continue;
            };
            let away = pos.center().distance(lamp.pos) as f32;
            // Near enough to OPEN raised to the distance over so short a way.
            let kept = (1.0 - away * (1.0 - OPEN[0])).max(0.0);
            self.values[i] = brighter(self.values[i], lamp.color.map(|c| c * kept));
        }
    }

    /// Spreads light down and to the right, or up and to the left when `back`.
    fn sweep(&mut self, back: bool) {
        let (w, h) = (self.width, self.height);
        for row in 0..h {
            for col in 0..w {
                // Positions along the sweep; mirrored when it runs backwards.
                let i = row * w + col;
                let at = |i: usize| if back { w * h - 1 - i } else { i };
                let here = at(i);
                let [straight, diagonal] = if self.solid[here] { SOLID } else { OPEN };
                let mut light = self.values[here];
                if col > 0 {
                    light = brighter(light, self.values[at(i - 1)].map(|c| c * straight));
                }
                if row > 0 {
                    light = brighter(light, self.values[at(i - w)].map(|c| c * straight));
                    if col > 0 {
                        light = brighter(light, self.values[at(i - w - 1)].map(|c| c * diagonal));
                    }
                    if col + 1 < w {
                        light = brighter(light, self.values[at(i - w + 1)].map(|c| c * diagonal));
                    }
                }
                self.values[here] = light;
            }
        }
    }
}

fn brighter(a: [f32; 3], b: [f32; 3]) -> [f32; 3] {
    [a[0].max(b[0]), a[1].max(b[1]), a[2].max(b[2])]
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::grid::tests::set;
    use crate::grid::{Cell, Kind};

    /// Rock with a wall behind it below row 4, and a tunnel along row 10.
    fn cave() -> Grid {
        Grid::generate(40, 20, |p| {
            let rock = Kind(u16::from(p.y >= 4 && !(p.y == 10 && p.x > 2)));
            Cell {
                front: rock,
                back: Kind(u16::from(p.y >= 4)),
            }
        })
    }

    fn lit(sky: f32, lamps: &[Lamp]) -> LightMap {
        let mut map = LightMap::default();
        map.compute(&cave(), &set(), TilePos::new(0, 0), 40, 20, [sky; 3], lamps);
        map
    }

    fn red(map: &LightMap, x: i32, y: i32) -> f32 {
        map.get(TilePos::new(x, y)).unwrap()[0]
    }

    #[test]
    fn the_sky_shows_through_an_open_wall() {
        let mut grid = Grid::generate(9, 9, |_| Cell::default());
        for x in 0..9 {
            grid.set_back(TilePos::new(x, 4), Kind(1));
            grid.set_back(TilePos::new(x, 6), Kind(3));
        }
        let mut map = LightMap::default();
        map.compute(&grid, &set(), TilePos::new(0, 0), 9, 9, [1.0; 3], &[]);
        assert!(red(&map, 4, 4) < 1.0, "rock");
        assert!(red(&map, 4, 6) < 1.0, "a ladder has a shape");
        assert_eq!(red(&map, 4, 5), 1.0);
    }

    #[test]
    fn daylight_stops_in_the_ground() {
        let map = lit(1.0, &[]);
        assert_eq!(red(&map, 20, 0), 1.0);
        assert!((red(&map, 20, 4) - 0.62).abs() < 1e-6);
        assert!(red(&map, 20, 10) < 0.06, "a tunnel's wall hides the sky");
    }

    #[test]
    fn a_lamp_fades_evenly_along_a_tunnel() {
        let lamp = Lamp {
            pos: DVec2::new(20.5, 10.5),
            color: [1.0, 0.5, 0.0],
        };
        let map = lit(0.0, &[lamp]);
        for d in 1..10 {
            let (left, right) = (red(&map, 20 - d, 10), red(&map, 20 + d, 10));
            assert!((left - right).abs() < 1e-6, "{d}: {left} and {right}");
            assert!(right < red(&map, 20 + d - 1, 10));
        }
        assert!(red(&map, 25, 10) > red(&map, 20, 13));
        let [r, g, b] = map.get(TilePos::new(22, 10)).unwrap();
        assert!((g - r * 0.5).abs() < 1e-6 && b == 0.0);
    }

    #[test]
    fn a_moving_lamp_never_jumps() {
        let at = |x: f64| {
            let lamp = Lamp {
                pos: DVec2::new(x, 10.5),
                color: [1.0; 3],
            };
            red(&lit(0.0, &[lamp]), 24, 10)
        };
        let mut last = at(18.0);
        for i in 1..=60 {
            let now = at(18.0 + f64::from(i) * 0.1);
            assert!((now - last).abs() < 0.02, "{last} to {now}");
            last = now;
        }
    }
}
