//! A window of water that moves step by step, with the sea around it.
//!
//! The water is that of [`terrain_hydro::flow`]: the cells carry slopes, so waves
//! keep their height, vertical motion gives each wave the speed of its length,
//! and a front that rises too fast breaks. This window adds a band along its rim
//! in which the water is led to the sea outside. What that takes or gives is
//! booked in [`Surf::outside`], so nothing is lost between the two.
use crate::rim::{self, Account, FILM, Rim};
use terrain_hydro::flow::{CELLS, Crew, Flow, Place, SIDE, Water};
use terrain_systems::Time;

pub use terrain_systems::GRAVITY as G;

/// Pieces of work side by side on the threads of the caller's pool.
pub struct Threads;
impl Crew for Threads {
    fn each<T: Send>(&self, items: &mut [T], work: impl Fn(&mut T) + Sync) {
        use rayon::prelude::*;
        // A tank of one row is done sooner than anybody wakes up.
        items.par_iter_mut().with_min_len(32).for_each(&work);
    }
}

pub struct Surf {
    /// Cells along X and Z, and their width, m.
    pub n: [usize; 2],
    pub dx: f64,
    /// Corner of the first cell, m.
    pub origin: [f64; 2],
    /// Manning's number of the bed, s/m^(1/3).
    pub rough: f64,
    pub bed: Vec<f64>,
    pub depth: Vec<f64>,
    /// Depth times velocity, m²/s.
    pub flow: [Vec<f64>; 2],
    /// How white the water is, from 0 to 1, where it breaks right now.
    pub white: Vec<f32>,
    /// Strength of the band along the rim, 1/s.
    strong: Vec<f64>,
    rim: Rim,
    /// The cell behind each number of the rim.
    order: Vec<usize>,
    /// What went to the sea, for a crest of one metre where the window is one cell
    /// wide.
    pub outside: Account,
    pub time: f64,
    /// Where the first cell lies on the lattice of the water.
    from: i128,
    water: Flow,
    /// Whether the water still has to be filled from the lists.
    touched: bool,
}

impl Surf {
    pub fn new(n: [usize; 2], dx: f64, bed: impl Fn(f64, f64) -> f64) -> Self {
        let count = n[0] * n[1];
        let zero = vec![0.; count];
        let mut water = Flow::new(dx, Time(0));
        water.waves = true;
        let mut t = Self {
            n,
            dx,
            origin: [0.; 2],
            rough: 0.,
            bed: zero.clone(),
            depth: zero.clone(),
            flow: [zero.clone(), zero.clone()],
            white: vec![0.; count],
            strong: zero,
            rim: Rim::default(),
            order: vec![],
            outside: Account::default(),
            time: 0.,
            from: 0,
            water,
            touched: true,
        };
        for i in 0..count {
            let [x, z] = t.at(i);
            t.bed[i] = bed(x, z);
        }
        t
    }
    /// The first row goes on behind the last one, as along an endless beach.
    pub fn endless(mut self) -> Self {
        self.water.endless(self.n[1] as i128);
        self
    }
    pub fn at(&self, i: usize) -> [f64; 2] {
        let [x, z] = [i % self.n[0], i / self.n[0]].map(|n| (n as f64 + 0.5) * self.dx);
        [x + self.origin[0], z + self.origin[1]]
    }
    pub fn level(&self, i: usize) -> f64 {
        self.bed[i] + self.depth[i]
    }
    pub fn velocity(&self, i: usize) -> [f64; 2] {
        let h = self.depth[i];
        if h > FILM {
            self.flow.each_ref().map(|q| q[i] / h)
        } else {
            [0.; 2]
        }
    }
    /// Level and velocity everywhere.
    pub fn fill(&mut self, state: impl Fn(f64, f64) -> [f64; 3]) {
        for i in 0..self.bed.len() {
            let [x, z] = self.at(i);
            let [level, u, w] = state(x, z);
            self.depth[i] = (level - self.bed[i]).max(0.);
            for (flow, v) in self.flow.iter_mut().zip([u, w]) {
                flow[i] = v * self.depth[i];
            }
        }
        self.touched = true;
    }
    /// Give a cell water and push, or take them: metres, and metres times m/s.
    pub fn add(&mut self, i: usize, more: f64, push: [f64; 2]) {
        self.pour();
        let (x, z) = (i % self.n[0], (i / self.n[0]) as i128 + self.from);
        let side = SIDE as i128;
        let key = [(x / SIDE) as i128, z.div_euclid(side)];
        let cell = x % SIDE + z.rem_euclid(side) as usize * SIDE;
        let Self {
            water, depth, flow, ..
        } = self;
        water.change(Place { level: 0, key }, |k, water| {
            if k == cell {
                let was = water.depth;
                water.depth += more;
                for (axis, push) in push.into_iter().enumerate() {
                    flow[axis][i] = was * water.speed[axis] + push;
                    water.speed[axis] = if water.depth > FILM {
                        flow[axis][i] / water.depth
                    } else {
                        0.
                    };
                }
                depth[i] = water.depth;
            }
        });
    }
    pub fn water(&self) -> f64 {
        self.depth.iter().sum::<f64>() * self.area()
    }
    fn area(&self) -> f64 {
        if self.n[1] == 1 {
            self.dx
        } else {
            self.dx * self.dx
        }
    }
    /// How often to look so that no wave crosses a cell in between, s.
    pub fn longest(&self) -> f64 {
        let fastest = (0..self.depth.len())
            .filter(|&i| self.depth[i] > FILM)
            .map(|i| {
                let [u, w] = self.velocity(i);
                u.abs().max(w.abs()) + (G * self.depth[i]).sqrt()
            })
            .fold(1e-9, f64::max);
        0.45 * self.dx / fastest
    }
    /// Gives the band a strength that grows to `most` over `width` from the
    /// sides named: low x, high x, low z, high z.
    pub fn edge(&mut self, width: f64, most: f64, sides: [bool; 4]) {
        self.edges(sides.map(|on| if on { [width, most] } else { [0.; 2] }));
    }
    /// The same with a width and a strength for each side.
    pub fn edges(&mut self, sides: [[f64; 2]; 4]) {
        let size = self.n.map(|n| n as f64 * self.dx);
        for i in 0..self.strong.len() {
            let [x, z] = [i % self.n[0], i / self.n[0]].map(|n| (n as f64 + 0.5) * self.dx);
            let to = [x, size[0] - x, z, size[1] - z];
            let strength = |k: usize| rim::strength(to[k], self.dx, sides[k]);
            self.strong[i] = (0..4).map(strength).fold(0., f64::max);
        }
        self.lead();
    }
    /// Strength of the band at a cell, 1/s.
    pub fn led(&self, i: usize) -> f64 {
        self.strong[i]
    }
    fn lead(&mut self) {
        let mut rim = Rim::default();
        let mut order = vec![];
        for (place, cells) in self.chunks() {
            let led =
                |(k, i): (usize, Option<usize>)| Some((k, i.filter(|i| self.strong[*i] > 0.)?));
            let cells: Vec<_> = cells.into_iter().enumerate().filter_map(led).collect();
            rim.lead(place, cells.iter().map(|&(k, i)| (k, self.strong[i])));
            order.extend(cells.iter().map(|c| c.1));
        }
        (self.rim, self.order) = (rim, order);
    }
    /// The cells of the band in the order in which [`step_by`](Self::step_by) asks
    /// for them.
    pub fn band(&self) -> impl Iterator<Item = [f64; 2]> + '_ {
        self.order.iter().map(|&i| self.at(i))
    }
    /// One step of `dt`. The sea outside is asked for level and velocity
    /// wherever the band has strength.
    pub fn step(&mut self, dt: f64, sea: impl Fn(f64, f64, f64) -> [f64; 3]) {
        let time = self.time + dt;
        let now: Vec<_> = self.band().map(|[x, z]| sea(x, z, time)).collect();
        self.step_by(dt, |k| now[k]);
    }
    /// The same with what the sea does at the end of the step at each cell of
    /// [`band`](Self::band), by its number there.
    pub fn step_by(&mut self, dt: f64, sea: impl Fn(usize) -> [f64; 3]) {
        self.pour();
        self.water.advance(self.water.now().after(dt), &Threads);
        self.time = self.water.now().seconds();
        let gone = self.rim.meet(&mut self.water, self.dx, dt, sea);
        // A window of one row stands for a metre of the crest.
        let per = self.area() / (self.dx * self.dx);
        self.outside
            .add(gone.water * per, gone.push.map(|p| p * per));
        self.read();
    }
    /// The places of the chunks that hold some cell, and the index of the first
    /// cell of each. Cells outside the window have none.
    fn chunks(&self) -> impl Iterator<Item = (Place, [Option<usize>; CELLS])> + use<> {
        let ([nx, nz], from) = (self.n.map(|n| n as i128), self.from);
        let side = SIDE as i128;
        let rows = from.div_euclid(side)..=(from + nz - 1).div_euclid(side);
        rows.flat_map(move |z| (0..=(nx - 1) / side).map(move |x| [x, z]))
            .map(move |key| {
                let cell = |i: usize| {
                    let [x, z] = [
                        key[0] * side + (i % SIDE) as i128,
                        key[1] * side + (i / SIDE) as i128 - from,
                    ];
                    (x < nx && (0..nz).contains(&z)).then(|| (x + z * nx) as usize)
                };
                (Place { level: 0, key }, std::array::from_fn(cell))
            })
    }
    /// From the lists to the water, if they were filled anew.
    fn pour(&mut self) {
        if !std::mem::take(&mut self.touched) {
            return;
        }
        // From Manning's number to the height at which the logarithm of the
        // speed ends: Strickler's grains, and a thirtieth of them.
        let rough = (21. * self.rough).powi(6) / 30.;
        for (place, cells) in self.chunks() {
            let list = cells.map(|i| {
                i.map(|i| Water {
                    bed: self.bed[i],
                    depth: self.depth[i],
                    speed: self.velocity(i),
                    rough,
                    dunes: 0.,
                })
            });
            self.water.set(place, list.into_iter().enumerate());
        }
    }
    /// And back.
    fn read(&mut self) {
        for (place, cells) in self.chunks() {
            let chunk = self.water.chunk(place).expect("it was written");
            for (k, i) in cells
                .into_iter()
                .enumerate()
                .filter_map(|(k, i)| Some((k, i?)))
            {
                let water = chunk.water(k);
                self.depth[i] = water.depth;
                for (flow, speed) in self.flow.iter_mut().zip(water.speed) {
                    flow[i] = speed * water.depth;
                }
                self.white[i] = chunk.white(k);
            }
        }
    }
    /// Moves the window `rows` cells along z. Water that falls out goes back to
    /// the sea outside, and water that comes in is taken from it. `fresh` gives
    /// bed, level and velocity.
    pub fn slide(&mut self, rows: usize, fresh: impl Fn(f64, f64) -> [f64; 4]) {
        let [nx, nz] = self.n;
        let cut = rows * nx;
        let area = self.area();
        for i in 0..cut {
            self.outside.water += self.depth[i] * area;
            for a in 0..2 {
                self.outside.push[a] += self.flow[a][i] * area;
            }
        }
        let gone: Vec<_> = self
            .chunks()
            .map(|(place, cells)| (place, cells.map(|i| i.is_some_and(|i| i < cut))))
            .collect();
        for (place, cells) in gone {
            let list = (0..CELLS).filter(|&k| cells[k]).map(|k| (k, None));
            if cells.iter().any(|c| *c) {
                self.water.set(place, list);
            }
        }
        for list in [&mut self.bed, &mut self.depth] {
            list.rotate_left(cut);
        }
        self.flow.iter_mut().for_each(|f| f.rotate_left(cut));
        self.white.rotate_left(cut);
        self.origin[1] += rows as f64 * self.dx;
        self.from += rows as i128;
        for i in (nz - rows) * nx..nz * nx {
            let [x, z] = self.at(i);
            let [bed, level, u, w] = fresh(x, z);
            let h = (level - bed).max(0.);
            (self.bed[i], self.depth[i], self.white[i]) = (bed, h, 0.);
            self.outside.water -= h * area;
            for (a, v) in [u, w].into_iter().enumerate() {
                self.flow[a][i] = v * h;
                self.outside.push[a] -= v * h * area;
            }
        }
        let rough = (21. * self.rough).powi(6) / 30.;
        for (place, cells) in self.chunks() {
            let new = |i: usize| i >= (nz - rows) * nx;
            if cells.iter().flatten().any(|&i| new(i)) {
                let list: Vec<_> = (0..CELLS)
                    .filter_map(|k| Some((k, cells[k].filter(|&i| new(i))?)))
                    .map(|(k, i)| {
                        let water = Water {
                            bed: self.bed[i],
                            depth: self.depth[i],
                            speed: self.velocity(i),
                            rough,
                            dunes: 0.,
                        };
                        (k, Some(water))
                    })
                    .collect();
                self.water.set(place, list);
            }
        }
        self.lead();
    }
    /// Neighbours before and behind on an axis, or the cell itself at an end.
    fn around(&self, i: usize, axis: usize) -> [usize; 2] {
        let (k, last, stride) = if axis == 0 {
            (i % self.n[0], self.n[0] - 1, 1)
        } else {
            (i / self.n[0], self.n[1] - 1, self.n[0])
        };
        [
            if k > 0 { i - stride } else { i },
            if k < last { i + stride } else { i },
        ]
    }
    /// Horizontal velocity at a height over the bed. The flow bends over the
    /// depth as that of a wave does, for which the cells know enough.
    pub fn feel(&self, i: usize, above: f64) -> [f64; 2] {
        let h = self.depth[i];
        let change = |axis: usize, i: usize, v: &dyn Fn(usize) -> f64| {
            let [a, b] = self.around(i, axis);
            let over = if a == i || b == i { 1. } else { 0.5 };
            (v(b) - v(a)) * over / self.dx
        };
        let spread = |i: usize| {
            [0, 1]
                .map(|axis| change(axis, i, &|k| self.velocity(k)[axis]))
                .iter()
                .sum::<f64>()
        };
        let mut v = self.velocity(i);
        for (axis, v) in v.iter_mut().enumerate() {
            *v += (h * h / 6. - 0.5 * above * above) * change(axis, i, &spread);
        }
        v
    }
}
