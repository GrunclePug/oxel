//! A ground without an engine, for experiments that take hours. It lies flat and
//! has a floor, sand on that and snow on top.
use crate::drift::law::{Snow, Surface};
use crate::drift::shape::{self, Beyond, Rim, SIDES, Side, Stands, Way, number};
use crate::drift::{CELL, CELLS, Drift, Ground, Key, Lies, SIDE, Spot, Weather, sweep};
use oxel_systems::{STANDARD_GRAVITY, Span, Time};
use std::collections::BTreeMap;

/// Density of loose sand and of snow that the wind laid down, kg/m³. Nothing
/// packs here, so it is the mean of drifts of half a metre (Tabler 1980).
const SAND: f64 = 1600.;
const LAID: f64 = 330.;

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Cell {
    /// Height in m of what the wind cannot move.
    pub floor: f64,
    /// kg/m².
    pub sand: f64,
    pub snow: f64,
    /// Density of the snow, kg/m³.
    pub density: f64,
    /// Height in m of the top of something that stands there, and the share of
    /// its face that lets the wind through.
    pub fence: Option<[f64; 2]>,
}
impl Default for Cell {
    fn default() -> Self {
        Self {
            floor: 0.,
            sand: 0.,
            snow: 0.,
            density: LAID,
            fence: None,
        }
    }
}
impl Cell {
    pub fn top(&self) -> f64 {
        self.floor + self.sand / SAND + self.snow / self.density
    }
    fn stands(&self) -> Stands {
        let stands = |[top, open]: [f64; 2]| Stands::new((top - self.top()).max(0.), open);
        self.fence.map(stands).unwrap_or_default()
    }
}

#[derive(Clone, Debug)]
pub struct Sheet {
    /// Cells along X and Z.
    size: [usize; 2],
    /// Whether what leaves on one side comes back on the other.
    round: [bool; 2],
    cells: Vec<Cell>,
    celsius: f64,
    /// Slope at which sand and snow slide.
    slides: [f64; 2],
    /// Downward gravitational acceleration, m/s².
    pub gravity: f64,
}

impl Sheet {
    /// So many tiles along X and Z, each cell by its place.
    pub fn new(tiles: [usize; 2], round: [bool; 2], cell: impl Fn(usize, usize) -> Cell) -> Self {
        let size = tiles.map(|n| n * SIDE);
        let cells = (0..size[0] * size[1]).map(|i| cell(i % size[0], i / size[0]));
        Self {
            size,
            round,
            cells: cells.collect(),
            celsius: -8.,
            // Dry sand, and fresh drift that already sticks.
            slides: [32_f64.to_radians().tan(), 1.],
            // One Earth g by default for standalone sheets.
            gravity: STANDARD_GRAVITY,
        }
    }
    pub fn cell(&self, x: usize, z: usize) -> &Cell {
        &self.cells[z * self.size[0] + x]
    }
    pub fn cell_mut(&mut self, x: usize, z: usize) -> &mut Cell {
        &mut self.cells[z * self.size[0] + x]
    }
    /// kg of snow and of sand.
    pub fn mass(&self) -> [f64; 2] {
        let sum = |k: fn(&Cell) -> f64| self.cells.iter().map(k).sum::<f64>() * CELL * CELL;
        [sum(|c| c.snow), sum(|c| c.sand)]
    }
    /// Tell the wind to look at all of it.
    pub fn expose(&self, drift: &mut Drift, now: Time) {
        for i in 0..self.cells.len() / CELLS {
            let wide = self.size[0] / SIDE;
            drift.touch([(i % wide) as i128, (i / wide) as i128], now);
        }
    }
    /// Let the wind blow from one time to another.
    pub fn blow(&mut self, drift: &mut Drift, weather: &Weather, [from, to]: [Time; 2]) {
        self.celsius = weather.celsius;
        drift.rises(weather, self.gravity(), from);
        drift.turn(self, weather, Span { from, to });
    }
    /// Drag on each cell over that on flat ground, in a wind of this way.
    pub fn drag(&self, way: [f64; 2]) -> Vec<f64> {
        let way = Way::new(way);
        let [wide, deep] = self.size.map(|n| n / SIDE);
        let mut rims = BTreeMap::new();
        let mut drag = vec![0.; self.cells.len()];
        // What comes against the wind takes a round for each tile.
        for _ in 0..wide + deep {
            for i in 0..wide * deep {
                let turn = |k: usize, n: usize, back: bool| if back { n - 1 - k } else { k };
                let x = turn(i % wide, wide, way.back[0]);
                let tile = [x as i128, turn(i / wide, deep, way.back[1]) as i128];
                let tops = std::array::from_fn(|c| self.cells[self.place(tile, c)].top());
                let around = SIDES.map(|(axis, high)| {
                    let next = self
                        .beyond(tile, (axis, high))
                        .and_then(|next| rims.get(&next));
                    next.map_or(Beyond::Alike, |r: &[[Rim; SIDE]; 4]| {
                        Beyond::Tile(&r[number((axis, !high))])
                    })
                });
                let stands = std::array::from_fn(|c| self.cells[self.place(tile, c)].stands());
                let (here, edges) = shape::over(&tops, &stands, &way, &around);
                rims.insert(tile, edges);
                (0..CELLS).for_each(|c| drag[self.place(tile, c)] = here[c]);
            }
        }
        drag
    }
    fn place(&self, tile: Key, cell: usize) -> usize {
        let x = tile[0] as usize * SIDE + cell % SIDE;
        let z = tile[1] as usize * SIDE + cell / SIDE;
        z * self.size[0] + x
    }
    fn spot(&self, cell: &Cell, air: f64) -> Spot {
        let g = self.gravity();
        let lies = if cell.snow > 0. {
            let surface = Snow::of(cell.density, self.celsius, false).surface(air, g);
            Lies::Loose {
                surface,
                stock: cell.snow,
                heap: cell.density,
            }
        } else if cell.sand > 0. {
            let surface = Surface::sand(sweep::SAND, 0., air, g);
            Lies::Loose {
                surface,
                stock: cell.sand,
                heap: SAND,
            }
        } else {
            Lies::Hard
        };
        Spot {
            top: cell.top(),
            lies,
            stands: cell.stands(),
        }
    }
    /// What is too steep slides to the next cell.
    fn slide(&mut self, tile: Key) {
        let [wide, deep] = self.size;
        for _ in 0..8 {
            let mut still = true;
            for i in 0..CELLS {
                let a = self.place(tile, i);
                let [x, z] = [a % wide, a / wide];
                for (axis, up) in [(0, true), (1, true), (0, false), (1, false)] {
                    let (k, n) = if axis == 0 { (x, wide) } else { (z, deep) };
                    let far = if up { k + 1 } else { k.wrapping_sub(1) };
                    let far = if far < n {
                        far
                    } else if self.round[axis] {
                        (k + if up { 1 } else { n - 1 }) % n
                    } else {
                        continue;
                    };
                    let b = if axis == 0 {
                        z * wide + far
                    } else {
                        far * wide + x
                    };
                    still &= !self.pour(a, b) & !self.pour(b, a);
                }
            }
            if still {
                return;
            }
        }
    }
    fn pour(&mut self, a: usize, b: usize) -> bool {
        let (from, onto) = (self.cells[a], self.cells[b]);
        let snow = from.snow > 0.;
        let slope = self.slides[usize::from(snow)] * CELL;
        let over = from.top() - onto.top() - slope;
        if over <= 1e-4 {
            return false;
        }
        if snow {
            let kg = (over / (1. / from.density + 1. / onto.density)).min(from.snow);
            self.cells[a].snow -= kg;
            self.lay(b, kg, from.density);
            kg > 0.
        } else {
            let kg = (0.5 * over * SAND).min(from.sand);
            self.cells[a].sand -= kg;
            self.cells[b].sand += kg;
            kg > 0.
        }
    }
    fn lay(&mut self, i: usize, kg: f64, density: f64) {
        let c = &mut self.cells[i];
        let volume = c.snow / c.density + kg / density;
        c.snow += kg;
        c.density = c.snow / volume;
    }
}

impl Ground for Sheet {
    fn gravity(&self) -> f64 {
        self.gravity.max(1e-3)
    }
    fn read(&mut self, tile: Key, spots: &mut [Spot; CELLS]) {
        let air = Weather::steady(0., 0., self.celsius).air;
        for (i, spot) in spots.iter_mut().enumerate() {
            *spot = self.spot(&self.cells[self.place(tile, i)], air);
        }
    }
    fn open(&mut self, tile: Key) -> Spot {
        let air = Weather::steady(0., 0., self.celsius).air;
        self.spot(&self.cells[self.place(tile, CELLS / 2 + SIDE / 2)], air)
    }
    fn change(&mut self, tile: Key, [snow, sand]: &[[f64; CELLS]; 2]) {
        for i in 0..CELLS {
            let place = self.place(tile, i);
            if snow[i] > 0. {
                self.lay(place, snow[i], LAID);
            }
            let cell = &mut self.cells[place];
            if snow[i] < 0. {
                cell.snow = (cell.snow + snow[i]).max(0.);
            }
            cell.sand = (cell.sand + sand[i]).max(0.);
        }
        self.slide(tile);
    }
    fn beyond(&self, tile: Key, (axis, high): Side) -> Option<Key> {
        let mut next = tile;
        let count = (self.size[axis] / SIDE) as i128;
        next[axis] += if high { 1 } else { -1 };
        if self.round[axis] {
            next[axis] = next[axis].rem_euclid(count);
        }
        (0..count).contains(&next[axis]).then_some(next)
    }
}
