//! What a system that simulates bodies of its own asks of the [`Land`] tile by
//! tile, beside what it asks around one place with [`Land::meet`].
use crate::{
    CELL, Land, Location,
    atlas::{Key, SIDE, add, tile},
    contact::Coupling,
    pressure::{self, Afloat, Floats, Holder},
    swell::Wave,
};
use oxel_soil::{Plate, THROWS};

/// Points along each side of a [`Land::floor`]. The last ones belong to the
/// next tile.
pub const FLOOR: usize = SIDE + 1;

/// Tiles go by their place in the lattice of tiles, cells by theirs in that of
/// cells.
impl Land {
    /// Rises with every tick.
    pub fn serial(&self) -> u64 {
        self.0.map.serial
    }
    /// The last tick that changed anything on the [`floor`](Self::floor) of a
    /// tile, or 0. A tile that comes back into memory may start over.
    pub fn stamp(&self, tile: Key) -> u64 {
        let map = &self.0.map;
        let last = |k| map.ids.get(&k).map_or(0, |&i| map.patches[i].stamp);
        [(0, 0), (1, 0), (0, 1), (1, 1)]
            .into_iter()
            .map(|(x, z)| last(add(tile, x, z)))
            .max()
            .expect("four tiles")
    }
    /// Elevation in m of the solid surface, snow included, at the cell centres
    /// of a tile and at the first ones beyond it: a row along +X for each step
    /// along +Z.
    pub fn floor(&self, tile: Key, heights: &mut [f64; FLOOR * FLOOR]) {
        let map = &self.0.map;
        let fine = map
            .ids
            .get(&tile)
            .map(|&i| &map.patches[i])
            .filter(|t| t.level == 0);
        for (i, height) in heights.iter_mut().enumerate() {
            let (x, z) = (i % FLOOR, i / FLOOR);
            *height = match fine {
                Some(t) if x < SIDE && z < SIDE => t.data[z * SIDE + x].env.water.bed,
                _ => self.bed([
                    tile[0] * SIDE as i128 + x as i128,
                    tile[1] * SIDE as i128 + z as i128,
                ]),
            };
        }
    }
    /// The same height for one cell.
    pub fn bed(&self, cell: Key) -> f64 {
        let map = &self.0.map;
        match map.index(cell).filter(|(t, _)| map.patches[*t].level == 0) {
            Some((t, i)) => map.patches[t].data[i].env.water.bed,
            None => map.full(cell).env.water.bed,
        }
    }
    /// Keep these tiles and their neighbours at full detail, wherever the
    /// pickup and the camera are. Holds until the next call.
    pub fn hold(&mut self, tiles: &[Key]) {
        if self.0.map.held != tiles {
            self.0.map.held = tiles.to_vec();
            self.0.map.replan = true;
        }
    }
    /// Whether a tile has water that moves in full detail.
    pub fn wet(&self, tile: Key) -> bool {
        let map = &self.0.map;
        map.ids
            .get(&tile)
            .map(|&i| &map.patches[i])
            .is_some_and(|t| t.wet && t.level == 0)
    }
    /// Whether a tile has water that moves in wider cells for now. Those know only the mean of
    /// what a body displaces. See [`hold`](Self::hold).
    pub fn wet_afar(&self, tile: Key) -> bool {
        let map = &self.0.map;
        let tile = map.ids.get(&tile).map(|&i| &map.patches[i]);
        tile.is_some_and(|t| t.wet && t.level > 0)
    }
    /// The level of the water over a cell in wider cells, m, and the share of the wider cell
    /// that one in full detail covers. All of its water may lie in that one. Nothing where it
    /// is dry.
    pub fn stage(&self, cell: Key) -> Option<[f64; 2]> {
        let map = &self.0.map;
        let (t, i) = map.index(cell)?;
        let tile = &map.patches[t];
        let e = &tile.data[i].env;
        (e.water.depth > crate::dynamics::FILM).then(|| [e.head(), CELL * CELL / tile.area()])
    }
    /// Whether the saved ground of a tile is still being read. Until it is here, a preview
    /// knows how much water a quarter of the tile has, but not in which cells.
    pub fn previews(&self, _tile: Key) -> bool {
        #[cfg(feature = "store")]
        {
            self.0.map.previews(_tile)
        }
        #[cfg(not(feature = "store"))]
        false
    }
    /// How the soil of a cell stands against something that digs into it.
    /// Nothing for rock, pavement and snow, and where the land is absent.
    pub fn bearing(&self, cell: Key) -> Option<Bearing> {
        let (tile, i) = self.0.map.index(cell)?;
        let c = &self.0.map.patches[tile].data[i];
        if c.env.snow_depth > 0.004 || c.layer.depth() < 0.01 {
            return None;
        }
        const WIDE: f64 = 0.3;
        let under = |pressure: f64| c.layer.strength_with(pressure, WIDE, &self.0.soil);
        let plate = Plate::of(3e5, c.layer.depth() + c.layer.rut, |p| under(p).sinkage)?;
        Some(Bearing {
            top: c.env.water.bed,
            rock: c.env.water.bed - c.layer.depth(),
            rut: c.layer.rut,
            plate,
            grip: under(plate.most).shear_pa / plate.most,
            density: c.layer.density(),
        })
    }
    /// Whether the water of a tile moves, and a body asleep on it has to look.
    pub fn flows(&self, tile: Key) -> bool {
        let map = &self.0.map;
        map.ids
            .get(&tile)
            .map(|&i| &map.patches[i])
            .is_some_and(|t| t.wet && t.awake > 0.)
    }
    /// The water over a cell. Nothing where the land is coarse or absent, or
    /// beyond the walls of a box.
    pub fn pool(&self, cell: Key) -> Option<Pool> {
        let map = &self.0.map;
        if let Some([low, high]) = map.site.walls()
            && (0..2).any(|k| cell[k] < low[k] || cell[k] >= high[k])
        {
            return None;
        }
        let (tile, i) = map
            .index(cell)
            .filter(|(t, _)| map.patches[*t].level == 0)?;
        let c = &map.patches[tile].data[i].env;
        let others = if c.displacement > 0. {
            map.floats.others(cell, c.displacement)
        } else {
            0.
        };
        Some(Pool {
            bed: c.water.bed,
            depth: c.water.depth,
            flow: [c.water.vx, c.water.vz],
            others,
        })
    }
    /// How far the waves that run on by themselves lift the water in the middle of a
    /// cell, and how they move it. The [`pool`](Self::pool) does not know of them.
    pub fn wave(&self, cell: Key) -> Wave {
        let at = Location {
            chart: 0,
            cell,
            local: [0.5 * CELL, 0., 0.5 * CELL],
        };
        let mut w = if self.0.swell.is_empty() {
            Wave::default()
        } else {
            self.0.swell.at(at)
        };
        if self.0.wind_sea.active > 0 {
            let ww = self.0.wind_wave_at(at);
            w.height += ww.height;
            w.slope[0] += ww.slope[0];
            w.slope[1] += ww.slope[1];
            w.velocity[0] += ww.velocity[0];
            w.velocity[1] += ww.velocity[1];
            w.velocity[2] += ww.velocity[2];
        }
        w
    }
    /// Whether waves run on anywhere.
    pub fn swells(&self) -> bool {
        !self.0.swell.is_empty() || self.0.wind_sea.active > 0
    }
    /// All water that the bodies of one system displace from now on, in the
    /// order of its cells. It holds until the next call. While nothing moves,
    /// nobody has to call.
    pub fn float(&mut self, cells: Vec<Afloat>) {
        debug_assert!(cells.is_sorted_by(|a, b| a.cell < b.cell));
        let map = &mut self.0.map;
        let mut old;
        (map.floats, old) = Floats::new(cells, std::mem::take(&mut map.floats));
        map.kept.join(&mut old);
        let (mut a, mut b) = (old.iter().peekable(), map.floats.cells().iter().peekable());
        while let Some(cell) = a.peek().into_iter().chain(b.peek()).map(|f| f.cell).min() {
            let was = a.next_if(|f| f.cell == cell);
            let is = b.next_if(|f| f.cell == cell);
            if was == is {
                continue;
            }
            let Some((t, i)) = map.index(cell).filter(|(t, _)| map.patches[*t].level == 0) else {
                continue;
            };
            let vehicles = vehicles(&map.holders, &map.guests, map.driver);
            let tile = &mut map.patches[t];
            map.kept.settle(tile, &old, vehicles);
            // One that nobody asked to make room, such as a crate of a saved world, may come
            // back to its place too.
            let [had, has] = [was, is].map(|f| f.map_or(0., |f| f.depth));
            let claimed = map.kept.claim(cell, has - had);
            let own = had + claimed.map_or(0., |f| f.depth);
            let c = &mut tile.data[i].env;
            let rest = pressure::rest(c.displacement, own);
            // The level of the others is what is left of the mean of both.
            let level = c.displacement_level_m.unwrap_or(0.);
            let without = |f: &Afloat| (level - f.level) * f.depth / rest;
            let theirs = if rest > 0. {
                level + was.map_or(0., without) + claimed.as_ref().map_or(0., without)
            } else {
                0.
            };
            let more = is.map_or(0., |f| f.depth);
            c.displacement = rest + more;
            c.displacement_level_m = (c.displacement > 0.).then(|| {
                is.map_or(theirs, |f| {
                    theirs + (f.level - theirs) * more / c.displacement
                })
            });
            let wet = c.water.depth > 0.;
            tile.touch_cell(map.serial, i);
            if wet {
                tile.wet = true;
            }
            if wet && map.water.detail != crate::WaterDetail::Off && tile.gives_way(i) {
                tile.jostled = true;
                map.replan |= tile.awake <= 0.;
                tile.awake = 1.;
            }
        }
    }
    /// All bodies that are near have come. What a saved world still holds back around a
    /// vehicle was that vehicle.
    pub fn arrived(&mut self) {
        self.0.map.kept.leave_vehicles();
    }
    /// Which of these cells something fills from the ground up that nothing moves, and up to
    /// which elevation in m: the wall of a quay, a pile. Its body still says in
    /// [`float`](Self::float) what it displaces. The water meets it as it meets rock, runs
    /// over it only above its top and does not push it. It holds until the next call.
    pub fn build(&mut self, tops: &[(Key, f64)]) {
        for (cell, depth) in std::mem::take(&mut self.0.map.owed) {
            give_back(&mut self.0, cell, depth);
        }
        let map = &mut self.0.map;
        let same = |(cell, top): &(Key, f64)| map.built.get(cell).is_some_and(|b| b.top == *top);
        if tops.len() == map.built.len() && tops.iter().all(same) {
            return;
        }
        let mut old = std::mem::take(&mut map.built);
        for &(cell, top) in tops {
            // Its body has drained the cell up to the level around it. A wave left some more
            // there, which would now stand on top.
            let map = &self.0.map;
            let was = old.remove(&cell);
            let within = was.is_none()
                && map.index(cell).is_some_and(|(t, i)| {
                    let t = &map.patches[t];
                    t.level == 0 && t.data[i].env.head() < top
                });
            let drained = match was {
                Some(was) => was.drained,
                None if within => self.drain(cell, f64::INFINITY),
                None => 0.,
            };
            self.0.map.built.insert(cell, Built { top, drained });
        }
        let mut gone: Vec<_> = old.into_iter().collect();
        gone.sort_unstable_by_key(|(cell, _)| *cell);
        for (cell, was) in gone {
            give_back(&mut self.0, cell, was.drained);
        }
    }
    /// What the water did to those bodies since the last call. Whoever makes water
    /// step at another rate than its bodies loses nothing and gets nothing twice.
    pub fn waves(&mut self) -> Waves {
        self.0.map.floats.take()
    }
    /// Something comes into a cell that has always been there, and displaces so much of it, in
    /// m. In a saved world the water may have stayed out of its place all the time. The answer
    /// is how much of the place was kept like that. It belongs to whoever asked, who says in
    /// the next [`float`](Self::float) that it is there. For the rest see [`drain`](Self::drain).
    pub fn claim(&mut self, cell: Key, depth: f64) -> f64 {
        let map = &mut self.0.map;
        let Some((t, _)) = map.index(cell).filter(|(t, _)| map.patches[*t].level == 0) else {
            return 0.;
        };
        let vehicles = vehicles(&map.holders, &map.guests, map.driver);
        let floats = map.floats.cells();
        map.kept.settle(&mut map.patches[t], floats, vehicles);
        map.kept.find(cell, depth)
    }
    /// Take this much water out of a cell, in m, or all that there is, and tell how
    /// much that was. For whoever puts something into it that has always been there:
    /// what it displaces then makes no wave. The rest keeps its speed and what it
    /// carries. It counts as an edit, in [`Diagnostics::edit_water_m3`](crate::Diagnostics).
    pub fn drain(&mut self, cell: Key, depth: f64) -> f64 {
        let bed = &mut self.0;
        let Some((t, i)) = bed.map.index(cell) else {
            return 0.;
        };
        let (serial, tile) = (bed.map.serial, &mut bed.map.patches[t]);
        let water = &mut tile.data[i].env.water;
        let taken = depth.min(water.depth).max(0.);
        water.depth -= taken;
        if taken > 0. {
            bed.trace.edit_water_m3 -= taken * tile.area();
            tile.touch_cell(serial, i);
        }
        taken
    }
    /// Push the water in a cell along X and Z, in N s. The answer is what it
    /// took: a film cannot take much.
    pub fn stir(&mut self, cell: Key, push: [f64; 2]) -> [f64; 2] {
        let map = &mut self.0.map;
        let Some((t, i)) = map.index(cell) else {
            return [0.; 2];
        };
        let tile = &mut map.patches[t];
        let area = tile.area();
        let took = tile.data[i].env.add_impulse(area, push);
        if took != [0.; 2] {
            map.replan |= tile.awake <= 0.;
            tile.touch_cell(map.serial, i);
            tile.awake = 1.;
        }
        took
    }
}

/// What fills a cell from the ground up that nothing moves.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Built {
    /// Elevation of its top, m.
    pub top: f64,
    /// Water that stood in its place when it came, in m, beside what its body displaces.
    drained: f64,
}

/// The tiles in which vehicles are.
fn vehicles(holders: &[Holder], guests: &[Key], driver: Key) -> impl Iterator<Item = Key> {
    let holders = holders.iter().map(|h| tile(h.at.cell));
    holders.chain(guests.iter().copied()).chain([driver])
}

/// Give water back to a cell, m, that [`Land::drain`] took from there. It has no speed. False
/// if that ground is not in memory.
fn pour(bed: &mut Coupling, cell: Key, depth: f64) -> bool {
    let Some((t, i)) = bed.map.index(cell) else {
        return false;
    };
    if depth <= 0. {
        return true;
    }
    let (serial, tile) = (bed.map.serial, &mut bed.map.patches[t]);
    // A wider cell has more room for it.
    let area = tile.area();
    let depth = depth * CELL * CELL / area;
    let w = &mut tile.data[i].env.water;
    let share = w.depth / (w.depth + depth);
    (w.vx, w.vz) = (w.vx * share, w.vz * share);
    w.depth += depth;
    bed.trace.edit_water_m3 += depth * area;
    tile.wet = true;
    tile.touch_cell(serial, i);
    if tile.gives_way(i) {
        bed.map.replan |= tile.awake <= 0.;
        tile.awake = 1.;
    }
    true
}
/// The same as soon as the ground is back.
fn give_back(bed: &mut Coupling, cell: Key, depth: f64) {
    if depth > 0. && !pour(bed, cell, depth) {
        bed.map.owed.push((cell, depth));
    }
}

impl crate::Domain {
    /// Somebody takes a body out that nobody is near enough to see, and will put it back when
    /// somebody comes. Until then water fills its place: so many m in each of these cells as it
    /// holds back there, but only up to the level around it. Whoever puts it back
    /// [`drain`](Land::drain)s the same out of there. So nobody needs to know how the body came
    /// into the water, or how much there was then. Both count as edits. Ground that is not in
    /// memory keeps the place free, and the body [`claim`](Land::claim)s it. So do wider cells:
    /// their mean of a lake and its bank does not tell how much belongs there.
    pub fn put_away(&mut self, holds: &[(Key, f64)]) {
        let bed = &mut self.bed;
        for &(cell, depth) in holds {
            let map = &mut bed.map;
            let around = map.floats.at(cell).map(|f| f.level);
            map.floats.less(cell, depth);
            let drained = map.built.remove(&cell).map_or(0., |was| was.drained);
            if let Some((t, i)) = map.index(cell) {
                let wider = map.patches[t].level > 0;
                let e = &mut map.patches[t].data[i].env;
                let level = around.or(e.displacement_level_m).unwrap_or(f64::INFINITY);
                if wider {
                    let level = if level.is_finite() { level } else { e.head() };
                    map.kept.add(Afloat { cell, depth, level });
                } else {
                    e.displacement = pressure::rest(e.displacement, depth);
                    if e.displacement == 0. {
                        e.displacement_level_m = None;
                    }
                    let missing = level - e.head();
                    pour(bed, cell, depth.min(missing));
                }
            }
            give_back(bed, cell, drained);
        }
    }
}

/// How soil stands against something that digs into it.
#[derive(serde::Serialize, serde::Deserialize, Clone, Copy, Debug, PartialEq)]
pub struct Bearing {
    /// Elevation of its surface and of the rock under it, m.
    pub top: f64,
    pub rock: f64,
    /// How far it was pressed down before, m.
    pub rut: f64,
    pub plate: Plate,
    /// Shear over pressure.
    pub grip: f64,
    /// kg/m³.
    pub density: f64,
}
impl Bearing {
    /// Pa against something that has gone `deep` metres into it at so many m/s.
    pub fn pressure(&self, deep: f64, speed: f64) -> f64 {
        self.plate.pressure(self.rut + deep) + THROWS * self.grip * self.density * speed * speed
    }
}

/// Impulses in N s along X (0) or Z (1) on the face between a cell and the next
/// one along that axis.
pub type Waves = Vec<((Key, usize), f64)>;

/// The water over one cell of [`crate::CELL`] metres.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Pool {
    /// Elevation of the solid surface, m.
    pub bed: f64,
    /// m of free water.
    pub depth: f64,
    /// Along X and Z, m/s.
    pub flow: [f64; 2],
    /// m that the pickup and others hold back. The surface stands so much higher.
    pub others: f64,
}
