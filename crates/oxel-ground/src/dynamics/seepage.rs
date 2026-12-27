//! Water in the ground. It sinks to the ground water, and that levels out
//! between columns (Dupuit). All of this is far slower than water that runs, so
//! it takes long steps, and only in tiles where it still moves.
use super::Network;
use crate::{
    atlas::{Atlas, Key},
    ground::GroundCell,
    workers,
};
use oxel_soil::pores;

/// Seconds from one pass to the next.
const STEP: f64 = 0.25;
/// A tile sinks its fresh water in every so many of them.
const TURNS: u64 = 4;
/// Water that comes or goes more slowly rests, m/s. That is 4 mm in an hour.
const STILL: f64 = oxel_hydro::STILL_SEEPAGE;
/// Passes after which a tile that seeps is asked whether its banks still stand.
const ASKS: u64 = 16;
/// Parts of a pass over which those that ask spread. A tick of 1/60 s is a fifteenth.
const SHARES: i128 = 31;

/// The ground water of a column.
#[derive(Clone, Copy, Default)]
struct Stand {
    /// Height of the rock below, of the water over it, and to which it would rise.
    floor: f64,
    water: f64,
    head: f64,
    /// Through full pores in m/s, and the share of the soil that is pores.
    speed: f64,
    pores: f64,
}
impl Stand {
    fn of(c: &GroundCell) -> Self {
        let (e, depth) = (&c.env, c.layer.depth());
        let (floor, water) = (c.layer.bed, e.ground_water());
        // Full to the top, it meets the water on the ground. So it does where that
        // water is about to fill what a neighbour has just drawn off.
        let missing = e.pore_capacity() - e.pore_water;
        let speed = if depth > 0. {
            pores::conductivity(c.layer.fractions())
        } else {
            0.
        };
        // Even without suction the pool can fill this much in one pass.
        // A trace of water on its way down must not switch the head back
        // and forth by the whole depth of the pool.
        let joins = e.soak <= 0. || missing <= speed * STEP;
        let open = depth <= 0. || water >= depth * (1. - 1e-9) || joins && e.water.depth > missing;
        let head = if open {
            // Below a standing wheel the water still presses on the
            // pores up to the incident surface. Counting liquid alone
            // would pump water out of the ground under every wheel.
            e.displacement_level_m
                .map_or_else(|| e.head(), |h| h.min(e.head()))
        } else {
            floor + water
        };
        if depth <= 0. {
            return Self {
                floor,
                head,
                pores: 1.,
                ..Self::default()
            };
        }
        Self {
            floor,
            water,
            head,
            speed,
            pores: e.pore_capacity() / depth,
        }
    }
}

/// The ground water of a tile during a pass.
#[derive(Default)]
struct Table {
    /// Something still moves in it, or in one beside it.
    seeps: bool,
    near: bool,
    /// Some of it has reached the ground water. What only sinks as yet does not count.
    full: bool,
    /// Its columns while one here or beside it is full, and what they gain, m³.
    stands: Vec<Stand>,
    flows: Vec<f64>,
    moves: bool,
}

#[derive(Default, serde::Serialize, serde::Deserialize)]
pub(super) struct Seepage {
    clock: f64,
    pass: u64,
    #[serde(skip)]
    tables: Vec<Table>,
    /// Tiles to ask before the next pass, each at its own share of the way there.
    due: Vec<(f64, Key)>,
}
impl Seepage {
    /// Tiles that got wetter are added to `soaked` from time to time.
    pub fn step(&mut self, map: &mut Atlas, network: &Network, dt: f64, soaked: &mut Vec<Key>) {
        self.clock += dt;
        // What is left over counts for the next pass. So all of them are as long, however
        // long the ticks are.
        while self.clock >= STEP * (1. - 1e-9) {
            self.clock = (self.clock - STEP).max(0.);
            soaked.extend(self.due.drain(..).map(|d| d.1));
            self.pass(map, network);
        }
        // Whoever has its turn before the next tick.
        let now = (self.clock + dt) / STEP;
        self.due.retain(|&(when, key)| {
            if when < now {
                soaked.push(key);
            }
            when >= now
        });
    }
    fn pass(&mut self, map: &mut Atlas, network: &Network) {
        if !map.patches.iter().any(|t| t.active && t.seeping) {
            return;
        }
        self.pass += 1;
        let (pass, serial) = (self.pass, map.serial);
        self.tables.resize_with(map.patches.len(), Table::default);
        workers::zip(&mut map.patches, &mut self.tables, |t, table| {
            (table.seeps, table.near, table.full, table.moves) =
                (t.active && t.seeping, false, false, false);
            table.stands.clear();
            table.flows.clear();
            if !table.seeps {
                return;
            }
            let turn = t.key[0]
                .wrapping_add(2 * t.key[1])
                .rem_euclid(i128::from(TURNS)) as u64;
            // Until its turn it cannot say whether anything still sinks.
            t.seeping = t.data.iter().any(|c| c.env.soak > 0.);
            if !t.seeping || turn != pass % TURNS {
                return;
            }
            t.seeping = false;
            for c in t.data.iter_mut() {
                if c.env.soak > 0. {
                    t.seeping |= c.env.percolate(STEP * TURNS as f64);
                }
            }
            if t.seeping {
                t.soak(serial);
            }
        });
        self.level(map, network);
        for &k in &network.tiles {
            let [x, z] = map.patches[k].key;
            let turn = x
                .wrapping_mul(5)
                .wrapping_add(z)
                .rem_euclid(i128::from(ASKS)) as u64;
            if !self.tables[k].seeps || turn != pass % ASKS {
                continue;
            }
            // To ask takes long, so they do not all do it in one tick. Which one is whose
            // follows from the place alone.
            let share = x
                .wrapping_mul(7)
                .wrapping_add(z.wrapping_mul(3))
                .rem_euclid(SHARES);
            self.due.push((share as f64 / SHARES as f64, [x, z]));
        }
    }
    /// Ground water flows from the higher table to the lower one.
    fn level(&mut self, map: &mut Atlas, network: &Network) {
        let (serial, tables) = (map.serial, &mut self.tables);
        for s in &network.spans {
            if tables[s.a].seeps || tables[s.b].seeps {
                (tables[s.a].near, tables[s.b].near) = (true, true);
            }
        }
        workers::zip(&mut map.patches, tables, |t, table| {
            table.full = table.near && t.data.iter().any(|c| c.env.pore_water > c.env.soak);
        });
        // Rain wets all of the land, and most of it has no ground water.
        for s in &network.spans {
            let [a, b] = [s.a, s.b].map(|k| (tables[k].seeps, tables[k].full));
            if (a.0 || b.0) && (a.1 || b.1) {
                (tables[s.a].moves, tables[s.b].moves) = (true, true);
            }
        }
        workers::zip(&mut map.patches, tables, |t, table| {
            if !std::mem::take(&mut table.moves) {
                return;
            }
            table.stands.extend(t.data.iter().map(Stand::of));
            table.flows.resize(t.data.len(), 0.);
        });
        for s in &network.spans {
            let [a, b] = [s.a, s.b].map(|k| &self.tables[k]);
            if !(a.seeps || b.seeps) || !(a.full || b.full) {
                continue;
            }
            let area = map.patches[s.a].area().min(map.patches[s.b].area());
            let mut moves = false;
            for e in &network.edges[s.edges.clone()] {
                let ends = [(s.a, e.a), (s.b, e.b)];
                let [one, two] = ends.map(|(k, i)| self.tables[k].stands[i]);
                let (h, l, hi, lo) = if one.head >= two.head {
                    (one, two, ends[0], ends[1])
                } else {
                    (two, one, ends[1], ends[0])
                };
                let (fall, wet) = (h.head - l.head, h.water - (l.floor - h.floor).max(0.));
                if wet <= 0. || fall <= 1e-6 {
                    continue;
                }
                // Bare rock beside it lets the water out as it comes.
                let speed = if l.speed > 0. {
                    (h.speed * l.speed).sqrt()
                } else {
                    h.speed
                };
                let rate = speed * wet * fall / s.distance * s.length;
                // In coarse gravel two columns level out within a step.
                let most = 0.2 * fall * h.pores.min(l.pores) * area;
                let volume = (rate * STEP).min(most).min(0.2 * wet * h.pores * area);
                if volume <= STILL * STEP * area {
                    continue;
                }
                self.tables[hi.0].flows[hi.1] -= volume;
                self.tables[lo.0].flows[lo.1] += volume;
                moves = true;
            }
            if moves {
                for k in [s.a, s.b] {
                    self.tables[k].moves = true;
                }
            }
        }
        workers::zip(&mut map.patches, &mut self.tables, |t, table| {
            if !table.moves {
                return;
            }
            t.seeping = true;
            let area = t.area();
            for (c, v) in t.data.iter_mut().zip(&table.flows) {
                // More than the pores hold comes out of the ground.
                if *v != 0. {
                    c.env.pore_water = (c.env.pore_water + v / area).max(c.env.soak);
                }
            }
            t.soak(serial);
        });
    }
}

#[cfg(test)]
mod tests {
    use crate::{Column, Domain, Location};
    fn stock(w: &Domain) -> f64 {
        w.inventory().water_equivalent_m3()
    }
    fn wait(w: &mut Domain, seconds: f64) {
        for _ in 0..(60. * seconds) as usize {
            w.step_empty(1. / 60., Location::ZERO);
        }
    }
    /// Height of the ground water.
    fn table(w: &Domain, x: f64) -> f64 {
        let at = Location::new(x, 0., 0.1);
        w.sample(at).height - w.soil_at(at).table
    }

    #[test]
    fn a_wetting_front_one_drop_from_full_keeps_the_head_of_the_pool() {
        let mut c = Column {
            soil: [0., 0.8, 0., 0.],
            height: -0.2,
            moisture: 0.3,
            water_level: Some(0.),
            ..Column::default()
        }
        .cell(10.);
        let full = super::Stand::of(&c);
        c.env.water.depth -= 0.19;
        c.env.displacement = 0.19;
        c.env.displacement_level_m = Some(0.);
        assert!((super::Stand::of(&c).head - full.head).abs() < 1e-9);
        c.env.displacement = 0.;
        c.env.displacement_level_m = None;
        c.env.water.depth += 0.19;
        c.env.pore_water -= 1e-6;
        c.env.soak = 1e-6;
        c.env.front = 1e-5;
        let almost = super::Stand::of(&c);
        assert!((almost.head - full.head).abs() < 1e-9, "{}", almost.head);

        // A substantial dry gap still separates the table and the pool.
        c.env.pore_water -= 0.02;
        assert!(super::Stand::of(&c).head < -0.2);
    }

    #[test]
    fn ground_water_levels_out_in_gravel_and_hardly_in_sand() {
        for (soil, seconds, moves) in [
            ([1., 0., 0., 0.], 300., true),
            ([0., 1., 0., 0.], 60., false),
        ] {
            let bank = move |[x, _]: [f64; 2]| Column {
                height: 1.,
                soil,
                moisture: 0.,
                water_level: Some(if x < 0. { 0.7 } else { 0.3 }),
                ..Default::default()
            };
            let mut w = Domain::new_box(bank, [[-2., -0.5], [2., 0.5]]);
            let before = stock(&w);
            wait(&mut w, seconds);
            let [left, right] = [-1.5, 1.5].map(|x| table(&w, x));
            assert_eq!(
                (left - right).abs() < 0.05,
                moves,
                "{left} m and {right} m after {seconds} s"
            );
            assert!((stock(&w) - before).abs() < 1e-9);
        }
    }

    #[test]
    fn waves_over_full_gravel_make_no_water_and_pump_none() {
        let ground = |[_, z]: [f64; 2]| Column {
            soil: [0.1, 0., 0., 0.],
            moisture: 1.,
            water_level: Some(0.15 + 0.02 * z),
            ..Default::default()
        };
        let mut w = Domain::new_box(ground, [[-0.6, -1.4], [0.6, 1.4]]);
        let before = stock(&w);
        // Long after the last wave it has not gone uphill through the gravel either.
        wait(&mut w, 90.);
        assert!(
            (stock(&w) - before).abs() < 1e-9,
            "{before} m3 became {}",
            stock(&w)
        );
        for z in [-1.3, 0., 1.3] {
            let level = w.sample(Location::new(0., 0., z)).liquid;
            assert!((level - 0.15).abs() < 0.002, "{level} m at {z}");
        }
    }

    #[test]
    fn a_pit_fills_from_the_ground_beside_it() {
        // Cut to below the ground water, in gravel that stands at its slope.
        let ground = |[x, _]: [f64; 2]| {
            let height = 1. - (0.6 * (x - 1.)).clamp(0., 0.7);
            Column {
                height,
                soil: [height, 0., 0., 0.],
                moisture: 0.,
                water_level: (x < 1.8).then_some(0.6),
                ..Default::default()
            }
        };
        let mut w = Domain::new_box(ground, [[-1.4, -0.3], [2.8, 0.3]]);
        let (pit, before) = (Location::new(2.6, 0., 0.), stock(&w));
        assert_eq!(w.sample(pit).water, 0.);
        wait(&mut w, 600.);
        let level = w.sample(pit).height + w.sample(pit).water;
        assert!(w.sample(pit).water > 0.05, "{} m", w.sample(pit).water);
        assert!(
            (level - table(&w, -1.2)).abs() < 0.05,
            "{level} m beside a table at {} m",
            table(&w, -1.2)
        );
        assert!((stock(&w) - before).abs() < 1e-9);
    }

    #[test]
    fn soaked_ground_comes_to_rest_and_then_costs_nothing() {
        let ground = |_: [f64; 2]| Column {
            soil: [0., 1., 0., 0.],
            moisture: 0.1,
            ..Default::default()
        };
        let mut w = Domain::new_box(ground, [[-1.5; 2], [1.5; 2]]);
        let map = &mut w.bed.map;
        for t in &mut map.patches {
            for c in t.data.iter_mut().take(100) {
                c.env.pore_water = 0.1;
                c.env.soak = 0.1;
            }
        }
        let (mut network, mut seepage) = (super::Network::default(), super::Seepage::default());
        network.build(map);
        let seeps = |map: &crate::atlas::Atlas| map.patches.iter().any(|t| t.seeping);
        seepage.step(map, &network, 0.25, &mut Vec::new());
        assert!(seeps(map));
        let hours = (1..48).find(|_| {
            for _ in 0..4 * 3600 {
                seepage.step(map, &network, 0.25, &mut Vec::new());
                if !seeps(map) {
                    return true;
                }
            }
            false
        });
        assert!(hours.is_some(), "still seeps after two days");
    }
}
