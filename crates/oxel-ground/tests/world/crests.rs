//! The water that is drawn round the pickup holds no spike, in any single tick.
use oxel_ground::divide::{Scenario, open};
use oxel_ground::{CELL, Controls, Domain, Location, Mesh, TyreKind};
use std::collections::HashMap;

/// Standing waves break once their crest is sharper than a right angle, and no
/// other wave gets as steep (Penney and Price 1952, Taylor 1953). So no point of the
/// water is higher than both of its neighbours by more than the way to them.
const STEEPEST: f64 = 1.;
/// Metres round the pickup that count.
const NEAR_M: f64 = 6.;
/// Half the width and the radius of its tyres in m.
const TYRE: [f64; 2] = [0.16, 0.42];

/// Ground, water on it, both in m, and where that is from the pickup.
type Heads = HashMap<[i64; 2], (f64, f64, [f64; 2])>;

/// How far a point stands above both of its neighbours, over the way to them,
/// along the axis where that is more. What the ground lifts does not count. Where
/// water ends within a tyre one sees the tread, so that is the surface there.
fn sharpest(heads: &Heads, wheels: &[Wheel], step: i64, pitch: f64) -> (f64, [i64; 2]) {
    let tread = |at: [f64; 2]| {
        wheels
            .iter()
            .filter_map(|w| w.top(at))
            .fold(f64::NEG_INFINITY, f64::max)
    };
    let seen = |k: [i64; 2]| heads.get(&k).map(|h| (h.0 + h.1.max(0.)).max(tread(h.2)));
    let mut worst = (0., [0; 2]);
    for (&k, &(ground, water, at)) in heads.iter().filter(|(_, h)| h.1 > 0.) {
        if ground + water < tread(at) {
            continue;
        }
        for [x, z] in [[step, 0], [0, step]] {
            let sides = [-1, 1].map(|s| seen([k[0] + s * x, k[1] + s * z]));
            let [Some(a), Some(b)] = sides else { continue };
            let over = (ground + water - a.max(b)).min(water) / pitch;
            if over > worst.0 {
                worst = (over, k);
            }
        }
    }
    worst
}
struct Wheel {
    /// Its middle from the pickup, how high that is, and which way its axle points.
    at: [f64; 2],
    height: f64,
    axle: [f64; 2],
}
impl Wheel {
    fn all(w: &Domain) -> [Self; 4] {
        let pose = w.pose();
        pose.wheels.map(|k| {
            let p = k.position.relative_to(pose.position);
            let [x, y, z, w] = k.orientation;
            let axle = [1. - 2. * (y * y + z * z), 2. * (x * z - w * y)];
            let long = axle[0].hypot(axle[1]);
            Self {
                at: [p[0], p[2]],
                height: k.position.relative_to(Location::ZERO)[1],
                axle: axle.map(|v| v / long),
            }
        })
    }
    /// How high its tread is over a place.
    fn top(&self, at: [f64; 2]) -> Option<f64> {
        let d = [at[0] - self.at[0], at[1] - self.at[1]];
        let [x, z] = self.axle;
        let (across, along) = (d[0] * x + d[1] * z, d[1] * x - d[0] * z);
        (across.abs() < TYRE[0] && along.abs() < TYRE[1])
            .then(|| self.height + (TYRE[1].powi(2) - along * along).sqrt())
    }
}
fn cells(w: &Domain) -> Heads {
    let home = w.pose().position;
    let n = (NEAR_M / CELL) as i64;
    let mut heads = Heads::new();
    for x in -n..=n {
        for z in -n..=n {
            let k = [home.cell[0] as i64 + x, home.cell[1] as i64 + z];
            let p = Location::at_cell(k[0].into(), k[1].into()).translated([
                0.5 * CELL,
                0.,
                0.5 * CELL,
            ]);
            let s = w.sample(p);
            let at = p.relative_to(home);
            heads.insert(k, (s.height, s.water, [at[0], at[2]]));
        }
    }
    heads
}
fn drawn(w: &Domain, mesh: &mut Mesh) -> Heads {
    let home = w.pose().position;
    w.mesh(home, NEAR_M, 2, mesh);
    let home = home.relative_to(mesh.anchor);
    let sea = mesh.anchor.relative_to(Location::ZERO)[1];
    let mut heads = Heads::new();
    let near = |x: f64, z: f64| [x - home[0], z - home[2]];
    for p in &mesh.pieces {
        let wide = 16. * f64::from(p.step);
        let [x, z] = near(
            f64::from(p.corner[0]) + 0.5 * wide,
            f64::from(p.corner[1]) + 0.5 * wide,
        );
        if x.abs().max(z.abs()) > NEAR_M + 0.5 * wide {
            continue;
        }
        let quarters = (0..4)
            .filter(|q| p.quarters >> q & 1 != 0)
            .map(|q| [8 * (q & 1), 8 * (q >> 1)]);
        for [i, j] in quarters.flat_map(|[i, j]| (0..81).map(move |k| [i + k % 9, j + k / 9])) {
            let v = mesh.post(p, [i, j]);
            let [x, y, z] = v.position.map(f64::from);
            let at = near(x, z);
            if at[0].abs().max(at[1].abs()) < NEAR_M {
                let k = [x, z].map(|v| (v / CELL * 4.).round() as i64);
                heads.insert(k, (sea + y, f64::from(v.water), at));
            }
        }
    }
    heads
}

/// A bend at the edge of the sea, a stop, and on again.
fn drive(rate: usize, seconds: usize) {
    let mut w = open(Scenario::SandcastleCoast, 42);
    w.relocate(Location::new(72., 0., 55.), 0.);
    let mut mesh = Mesh::default();
    let mut faults = Vec::new();
    let mut worst = [0_f64; 2];
    for tick in 0..rate * seconds {
        let goes = tick % (12 * rate) < 7 * rate;
        let controls = Controls {
            throttle: if goes { 0.6 } else { 0. },
            steer: if goes { 0.35 } else { 0. },
            brake: !goes,
            tyre: TyreKind::OffRoad,
            ..Default::default()
        };
        w.step(1. / rate as f64, controls);
        let wheels = Wheel::all(&w);
        // Vertices lie half a cell apart, in quarters of a cell.
        let seen = [(cells(&w), 1, CELL), (drawn(&w, &mut mesh), 2, 0.5 * CELL)];
        for (i, (heads, step, pitch)) in seen.iter().enumerate() {
            let (over, k) = sharpest(heads, &wheels, *step, *pitch);
            worst[i] = worst[i].max(over);
            if over > STEEPEST {
                let (_, water, at) = heads[&k];
                faults.push(format!(
                    "{} {:.2} s: slope {over:.2} on {water:.2} m of water at {at:.2?}",
                    ["cells", "drawn"][i],
                    tick as f64 / rate as f64,
                ));
            }
        }
    }
    println!("{rate} steps/s: the steepest is {worst:.2?} in the cells and as drawn");
    assert!(
        faults.is_empty(),
        "{} spikes\n{}",
        faults.len(),
        faults[..faults.len().min(20)].join("\n")
    );
}
#[test]
fn no_spike_stands_in_the_water_at_15_steps_a_second() {
    drive(15, 20);
}
#[test]
fn no_spike_stands_in_the_water_at_60_steps_a_second() {
    drive(60, 20);
}
#[test]
fn no_spike_stands_in_the_water_at_240_steps_a_second() {
    drive(240, 20);
}
