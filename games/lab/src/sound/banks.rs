//! Listen to fixed patches of the world so walking or turning never
//! carries the river or a strip of grass along with the listener.
use super::{Domain, Listener, Location, Report, Weather, air::blocked};
use glam::DVec3;
use oxel_audio::occlusion::obstruction;
use oxel_ground::systems::CELL;

#[derive(Default)]
pub(super) struct Banks {
    wet: Vec<Patch>,
    pub plants: Vec<(Location, f64, f64)>,
    screens: [f32; 8],
}
struct Patch {
    at: Location,
    flow: f32,
    edge: bool,
    drop: f32,
    rain: f32,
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
        // A patch is 32 terrain cells (4.5 metres). Keep an outer row
        // to distinguish a shoreline from the edge of the search.
        const SIDE: usize = 9;
        let origin = at.cell.map(|c| c.div_euclid(32) * 32 + 16);
        let position = |i: usize| {
            Location::at_cell(
                origin[0] + (i % SIDE) as i128 * 32 - 128,
                origin[1] + (i / SIDE) as i128 * 32 - 128,
            )
            .on(at.chart)
        };
        let samples = std::array::from_fn::<_, { SIDE * SIDE }, _>(|i| world.sample(position(i)));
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
                let rain = if report.falling.misses(p) {
                    0.
                } else {
                    report.falling.rain.max(0.).sqrt() as f32
                };
                self.wet.push(Patch {
                    at: p,
                    flow: x.hypot(z).min(8.) as f32,
                    edge,
                    drop: (drop - 0.3).clamp(0., 8.) as f32,
                    rain,
                });
            } else {
                let grass = (bed.turf[0] + bed.turf[1]).min(1.);
                if grass <= 0. && bed.crowns <= 0. {
                    continue;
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
            let wind = DVec3::from(world.wind_at(patch.at, 2.)).length() as f32;
            // Fade the boundary as a new strip enters the survey.
            let edge = (1.
                - ((offset.x.abs().max(offset.z.abs()) / (32. * CELL)) - 2.).clamp(0., 1.))
                as f32;
            let gain = edge * if weather.cab { 0.22 } else { 1. };
            let lap = if patch.edge {
                0.004 * wind.min(18.)
            } else {
                0.
            };
            let rush = 0.036 * patch.flow;
            let plunge = (patch.flow * patch.drop).sqrt();
            weather
                .river
                .part(listener, offset, gain * (lap + rush), patch.flow, cover);
            weather
                .rain_on_water
                .part(listener, offset, gain * 0.22 * patch.rain, 0., cover);
            weather.spray.part(
                listener,
                offset,
                gain * (0.012 * plunge + 0.25 * lap),
                patch.flow,
                cover,
            );
            weather
                .falls
                .part(listener, offset, gain * 0.09 * plunge, patch.flow, cover);
        }
    }
}
