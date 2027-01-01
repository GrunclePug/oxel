//! Listen to fixed patches of the world so walking or turning never
//! carries the river or a strip of grass along with the listener.
use super::{Domain, Listener, Location, Report, Weather, air::blocked};
use glam::DVec3;
use oxel_audio::occlusion::obstruction;
use oxel_ground::{TerrainSample, systems::CELL};

/// Patches along a side of the survey. A patch is 32 terrain cells (4.5 metres). Keep an
/// outer row to distinguish a shoreline from the edge of the search.
const SIDE: usize = 9;
/// Seconds in which every patch has its turn to be read again. A brook rises and grass is
/// pressed down over many seconds, and a patch that comes into the survey is read at once.
const ROUND: f64 = 0.25;

/// What lay at each patch when somebody last looked. Most stay in the survey from one look
/// to the next, and to read them all each time cost more than all the rest of the sound.
#[derive(Default)]
struct Beds {
    chart: u32,
    origin: [i128; 2],
    read: Option<f64>,
    beds: Vec<TerrainSample>,
    /// The patch whose turn it is, counted from a corner of the survey.
    turn: usize,
    #[cfg(test)]
    reads: usize,
}

impl Beds {
    /// The patches around a place, each read in the last [`ROUND`] seconds or so.
    fn look(&mut self, world: &Domain, origin: [i128; 2], at: Location) -> &[TerrainSample] {
        let now = world.graph().now().seconds();
        let position = |i: usize| patch(origin, i).on(at.chart);
        let elapsed = self.read.replace(now).map_or(f64::INFINITY, |t| now - t);
        let whole = !(0. ..ROUND).contains(&elapsed) || self.chart != at.chart;
        let count = SIDE * SIDE;
        let due = (elapsed / ROUND * count as f64).ceil().min(count as f64) as usize;
        let turn = self.turn;
        self.turn = (turn + due) % count;
        let by = [0, 1].map(|k| (origin[k] - self.origin[k]) / 32);
        let old = std::mem::take(&mut self.beds);
        self.beds = (0..count)
            .map(|i| {
                let from = [(i % SIDE) as i128 + by[0], (i / SIDE) as i128 + by[1]];
                let stays = from.iter().all(|v| (0..SIDE as i128).contains(v));
                if !whole && stays && (i + count - turn) % count >= due {
                    return old[from[0] as usize + SIDE * from[1] as usize];
                }
                #[cfg(test)]
                {
                    self.reads += 1;
                }
                world.sample(position(i))
            })
            .collect();
        (self.chart, self.origin) = (at.chart, origin);
        &self.beds
    }
}

fn patch(origin: [i128; 2], i: usize) -> Location {
    Location::at_cell(
        origin[0] + (i % SIDE) as i128 * 32 - 128,
        origin[1] + (i / SIDE) as i128 * 32 - 128,
    )
}

#[derive(Default)]
pub(super) struct Banks {
    beds: Beds,
    wet: Vec<Patch>,
    pub surveyed: Option<(f64, [i128; 2])>,
    pub grass: Vec<Location>,
    pub shore: Vec<Location>,
    pub plants: Vec<(Location, f64, f64)>,
    screens: [f32; 8],
}
struct Patch {
    at: Location,
    flow: f32,
    edge: bool,
    current: [f32; 3],
    rain: f32,
}

// Divide sound power between a shallow brook, a deep current and
// breaking water. Waves can no longer run upstream at a Froude number
// of one. Ease in the sound over rocks on either side of that speed.
fn current(speed: f32, depth: f32, drop: f32, gravity: f32) -> [f32; 3] {
    let deep = ((depth - 0.12) / 0.8).clamp(0., 1.);
    let wave = (gravity * depth).max(0.01).sqrt();
    let broken = (speed / wave - 0.55).clamp(0., 1.);
    let rush = 0.036 * speed;
    let steady = rush * (1. - broken).sqrt();
    [
        steady * (1. - deep).sqrt(),
        steady * deep.sqrt(),
        rush * broken.sqrt() + 0.09 * (speed * drop).sqrt(),
    ]
}

fn sector(offset: DVec3) -> usize {
    let x = offset.x;
    let z = offset.z;
    usize::from(x < 0.) * 4 + usize::from(z < 0.) * 2 + usize::from(x.abs() > z.abs())
}

impl Banks {
    pub fn cover(&self, offset: DVec3) -> f32 {
        self.screens[sector(offset)]
    }
    pub fn survey(&mut self, world: &Domain, report: &Report, listener: &Listener, at: Location) {
        let origin = at.cell.map(|c| c.div_euclid(32) * 32 + 16);
        let position = |i: usize| patch(origin, i).on(at.chart);
        let samples = self.beds.look(world, origin, at);
        self.surveyed = Some((world.graph().now().seconds(), origin));
        self.grass.clear();
        self.shore.clear();
        self.wet.clear();
        self.plants.clear();
        let mut nearest = [None; 8];
        for i in SIDE..SIDE * (SIDE - 1) {
            if i % SIDE == 0 || i % SIDE == SIDE - 1 {
                continue;
            }
            let bed = &samples[i];
            let surface = bed.height + bed.water;
            let p = position(i).translated([0., surface, 0.]);
            if bed.water > 0.02 {
                let mut edge = false;
                let mut drop = 0_f64;
                for j in [i - 1, i + 1, i - SIDE, i + SIDE] {
                    let neighbour = &samples[j];
                    if neighbour.water < 0.02 {
                        edge = true;
                    } else {
                        drop = drop.max(surface - neighbour.height - neighbour.water);
                    }
                }
                let [x, z] = bed.flow;
                let flow = x.hypot(z).min(8.) as f32;
                let rain = if report.falling.misses(p) {
                    0.
                } else {
                    report.falling.rain.max(0.).sqrt() as f32
                };
                if edge && flow < 0.65 && bed.snow < 0.01 {
                    self.shore.push(p);
                }
                self.wet.push(Patch {
                    at: p,
                    flow,
                    edge,
                    current: current(
                        flow,
                        bed.water as f32,
                        (drop - 0.3).clamp(0., 8.) as f32,
                        report.gravity as f32,
                    ),
                    rain,
                });
            } else {
                let grass = (bed.turf[0] + bed.turf[1]).min(1.);
                if grass <= 0. && bed.crowns <= 0. {
                    continue;
                }
                if grass > 0.20 && bed.snow < 0.01 && bed.crowns < 0.65 {
                    self.grass.push(p);
                }
                self.plants.push((p, grass, bed.crowns));
            }
            let offset = DVec3::from(p.relative_to(at)) + 0.4 * DVec3::Y;
            let best = &mut nearest[sector(offset)];
            if best.is_none_or(|v: DVec3| v.length_squared() > offset.length_squared()) {
                *best = Some(offset);
            }
        }
        // Nearby patches in the same sector share the opening past a
        // wall. Bound the ray count even in dense stands of trees.
        self.screens = nearest.map(|v| {
            v.map_or(0., |p| {
                obstruction(listener, p, |start, end| {
                    blocked(
                        world,
                        report,
                        at.translated(start.to_array()),
                        at.translated(end.to_array()),
                    )
                })
            })
        });
    }

    pub fn water(&self, world: &Domain, listener: &Listener, at: Location, weather: &mut Weather) {
        for patch in &self.wet {
            let offset = DVec3::from(patch.at.relative_to(at));
            let cover = self.cover(offset);
            // Fade the boundary as a new strip enters the survey.
            let edge = (1.
                - ((offset.x.abs().max(offset.z.abs()) / (32. * CELL)) - 2.).clamp(0., 1.))
                as f32;
            let gain = edge * if weather.cab { 0.22 } else { 1. };
            if patch.edge {
                let wind = DVec3::from(world.wind_at(patch.at, 2.)).length() as f32;
                let lap = 0.004 * wind.min(18.) / (1. + patch.flow * patch.flow);
                weather
                    .shore
                    .part(listener, offset, gain * lap, wind, cover);
            }
            for (sound, level) in [&mut weather.brook, &mut weather.river, &mut weather.falls]
                .into_iter()
                .zip(patch.current)
            {
                sound.part(listener, offset, gain * level, patch.flow, cover);
            }
            weather
                .rain_on_water
                .part(listener, offset, gain * 0.22 * patch.rain, 0., cover);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Who drives past at 12 m/s reads each patch as it comes into reach and four times a
    /// second after that, not ten times. What the survey tells is what lies there.
    #[test]
    fn a_survey_reads_new_patches_at_once_and_the_others_in_turn() {
        use oxel_ground::Column;
        let count = SIDE * SIDE;
        for hz in [30., 60., 144.] {
            let mut world = Domain::new_empty(|[x, z]: [f64; 2]| Column {
                height: 0.3 * (0.2 * x).sin() + 0.2 * (0.3 * z).cos(),
                ..Default::default()
            });
            let mut beds = Beds::default();
            let (mut last, mut surveys) = (f64::NEG_INFINITY, 0);
            let start = world.graph().now().seconds();
            for i in 0..(4. * hz) as usize {
                let at = Location::new(12. * i as f64 / hz, 2., 5. * i as f64 / hz);
                world.step_with(1. / hz, at, |_, _, _| {});
                let now = world.graph().now().seconds();
                if now - last < 0.1 {
                    continue;
                }
                last = now;
                surveys += 1;
                let origin = at.cell.map(|c| c.div_euclid(32) * 32 + 16);
                let seen = beds.look(&world, origin, at);
                for (n, bed) in seen.iter().enumerate() {
                    assert_eq!(bed.height, world.sample(patch(origin, n)).height);
                }
            }
            // The first look, sixteen rounds of a quarter of a second, and a row for each 4.5 m.
            let seconds = world.graph().now().seconds() - start;
            let rows = (17. * seconds / (32. * CELL)).ceil() as usize + 2;
            let most = count + (seconds / ROUND * count as f64) as usize + surveys + rows * SIDE;
            assert!(beds.reads > count * 8, "{} reads", beds.reads);
            assert!(
                beds.reads <= most,
                "{} of {most} reads at {hz} Hz",
                beds.reads
            );
            assert!(3 * beds.reads < 2 * surveys * count, "{surveys} surveys");
            // Another chart, or a clock that was set back, starts anew.
            let (before, at) = (beds.reads, Location::ZERO.on(7));
            beds.look(&world, [16; 2], at);
            assert_eq!(beds.reads - before, count);
        }
    }

    #[test]
    fn depth_and_speed_choose_the_water_at_each_patch() {
        assert_eq!(current(0., 1., 1., 9.81), [0.; 3]);
        let [small, large, rough] = current(0.5, 0.1, 0., 9.81);
        assert!(small > 0. && large == 0. && rough == 0.);
        let [small, large, rough] = current(0.5, 1., 0., 9.81);
        assert!(small == 0. && large > 0. && rough == 0.);
        let [small, large, rough] = current(2., 0.1, 0., 9.81);
        assert!(small == 0. && large == 0. && rough > 0.);
        assert!(current(2., 0.1, 1., 9.81)[2] > rough);
    }
}
