//! The water law of the engine on cells of any size, without a world around it.
//!
//! The water runs as [`water::flow`], and each column exchanges what
//! [`water::exchange_column`] says, in the order of a tick in `oxel-ground`. What a rig
//! reads here is the law. What it reads in a `Domain` is the law on cells of 14 cm.
use oxel_ground::systems::{Ladder, Time};
use oxel_hydro as water;
use water::flow::{Alone, Cargo, Flow, Place, SIDE, Water};

/// Water between four walls.
pub struct Flume {
    /// Edge of a cell in metres.
    pub cell: f64,
    /// Number of cells along X and Z.
    pub size: [usize; 2],
    pub columns: Vec<water::Column>,
    flow: Flow,
}

/// Longest time in seconds for which the columns wait for each other, as in the game.
const LONGEST: f64 = 1. / 60.;

impl Flume {
    /// Bed and water level in metres at `[x, z]`, with the origin in one corner.
    /// The bed holds no water unless a rig gives the columns soil.
    pub fn new(cell: f64, size: [f64; 2], shape: impl Fn([f64; 2]) -> [f64; 2]) -> Self {
        let size = size.map(|s| ((s / cell).round() as usize).max(1));
        let columns: Vec<_> = (0..size[0] * size[1])
            .map(|i| {
                let [bed, level] =
                    shape([i % size[0], i / size[0]].map(|k| (k as f64 + 0.5) * cell));
                let mut c = water::Column::default();
                c.water.bed = bed;
                c.water.depth = (level - bed).max(0.);
                c
            })
            .collect();
        Self {
            cell,
            size,
            flow: Flow::new(cell, Time(0)),
            columns,
        }
    }
    /// The column over `[x, z]`.
    pub fn at(&self, at: [f64; 2]) -> &water::Column {
        &self.columns[self.index(at)]
    }
    pub fn index(&self, at: [f64; 2]) -> usize {
        let [x, z] = [0, 1].map(|a| ((at[a] / self.cell) as usize).min(self.size[a] - 1));
        x + z * self.size[0]
    }
    /// Level of the water, or of the bed where it is dry.
    pub fn level(&self, at: [f64; 2]) -> f64 {
        self.at(at).head()
    }
    /// Moves on by `time` seconds.
    pub fn run(&mut self, mut time: f64) {
        while time > 1e-12 {
            time -= self.step(time);
        }
    }
    /// One step of at most `longest` seconds. Returns its length.
    pub fn step(&mut self, longest: f64) -> f64 {
        let dt = longest.min(LONGEST);
        let (flow, size) = (&mut self.flow, self.size);
        let ladder = Ladder::new(dt, flow.now());
        flow.follow(ladder);
        let chunks = |k: usize| (0..size[k].div_ceil(SIDE)).map(move |i| i as i128);
        let places: Vec<_> = chunks(1)
            .flat_map(|z| {
                chunks(0).map(move |x| Place {
                    level: 0,
                    key: [x, z],
                })
            })
            .collect();
        // Cells of a chunk, with the column of each.
        let cells = |p: Place| {
            let [x, z] = p.key.map(|k| k as usize * SIDE);
            (0..SIDE * SIDE)
                .map(move |i| (i, [x + i % SIDE, z + i / SIDE]))
                .filter(move |(_, [x, z])| *x < size[0] && *z < size[1])
                .map(move |(i, [x, z])| (i, x + z * size[0]))
        };
        for &place in &places {
            let water = |k: usize| {
                let (c, [rough, dunes]) = (&self.columns[k], self.columns[k].bumps());
                let w = &c.water;
                Water {
                    bed: c.hydraulic_bed(),
                    depth: w.depth,
                    speed: [w.vx, w.vz],
                    rough,
                    dunes,
                }
            };
            flow.set(place, cells(place).map(|(i, k)| (i, Some(water(k)))));
            flow.load(
                place,
                cells(place).map(|(i, k)| (i, self.columns[k].water.cargo)),
            );
        }
        flow.advance(ladder.after(flow.now(), 1), &Alone);
        for &place in &places {
            let chunk = flow.chunk(place).expect("it was filled");
            for (i, k) in cells(place) {
                let (now, w) = (chunk.water(i), &mut self.columns[k].water);
                (w.depth, w.vx, w.vz) = (now.depth, now.speed[0], now.speed[1]);
                w.cargo = chunk.cargo(i).copied().unwrap_or(Cargo::default());
            }
        }
        for c in &mut self.columns {
            water::exchange_column(c, water::Forcing::default(), dt);
        }
        dt
    }
}
