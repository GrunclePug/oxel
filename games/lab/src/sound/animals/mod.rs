//! Animal voices move with their callers. The simulation places the
//! callers and dates their phrases. The mixer only follows the paths.
mod habitat;
mod song;
#[cfg(test)]
mod tests;

use super::{Domain, Listener, Location, Path, Report, air::blocked_over, banks::Banks};
use glam::DVec3;
use habitat::{Habitat, Rule};
use oxel_audio::{
    live::calls::{Calls, Kind},
    occlusion::{Screen, obstruction},
};
use oxel_ground::systems::Time;
use oxel_plants::{grove::Tile, math::Draw};
use song::{Conditions, Disturbance, Phrase, State, Sun};
use std::collections::BTreeMap;

fn draw(seed: u64) -> f64 {
    Draw(seed).next()
}

// The animal owns the dated phrase, with no audio buffer or mixer handle.
#[derive(Clone, Copy)]
struct Caller {
    id: u64,
    rule: &'static Rule,
    at: Location,
    height: f64,
    state: State,
    tile: Option<Tile>,
    screen: Screen,
}

impl Caller {
    fn new(rule: &'static Rule, at: Location, height: f64, id: u64, now: f64) -> Self {
        Self {
            id,
            rule,
            at,
            height,
            state: State::new(id, rule.period, now),
            tile: None,
            screen: Screen::default(),
        }
    }

    fn heard(&self, eye: Location, now: f64) -> Option<(Phrase, DVec3, f32)> {
        let p = self.state.playing?;
        if now > p.end() + 0.3 || eye.chart != self.at.chart {
            return None;
        }
        // Fade before leaving the surveyed stands or ground patches.
        let [x, y, z] = self.at.relative_to(eye);
        let reach = if self.tile.is_some() { 36. } else { 14. };
        let edge = ((reach - x.abs().max(z.abs())) / (reach / 3.)).clamp(0., 1.);
        if edge == 0. || y.abs() > 60. {
            return None;
        }
        let level = if p.kind == Kind::Wings {
            0.42
        } else {
            self.rule.level
        };
        Some((p, DVec3::new(x, y, z), level * edge as f32))
    }
}

pub(super) struct View<'a> {
    pub world: &'a Domain,
    pub report: &'a Report,
    pub eye: Location,
    pub listener: &'a Listener,
    pub velocity: DVec3,
    pub underwater: bool,
}

// Outside the active ground a sample can grow a whole new column. Share
// those heights between neighbouring rays on a 56 cm lattice, a little
// finer than the 65 cm steps along a ray. Read active ground directly.
#[derive(Default)]
struct Heights {
    cells: BTreeMap<[i128; 2], (f64, f64)>,
    prune: f64,
}

impl Heights {
    fn height(&mut self, world: &Domain, at: Location, now: f64) -> f64 {
        if world.contact_patch(at).is_some() {
            return world.sample(at).height;
        }
        if now >= self.prune {
            self.cells.retain(|_, (seen, _)| now - *seen < 3.);
            self.prune = now + 1.;
        }
        let key = at.cell.map(|v| v.div_euclid(4) * 4 + 2);
        let (_, h) = self
            .cells
            .entry(key)
            .or_insert_with(|| (now, world.physics_cell(key).env.water.bed));
        *h
    }
}

#[derive(Default)]
pub(super) struct Animals {
    ground: Heights,
    habitat: Habitat,
    callers: Vec<Caller>,
    nearby: Vec<Disturbance>,
    last: Option<f64>,
}

impl Animals {
    pub fn hear(&mut self, banks: &Banks, view: View<'_>) -> Calls {
        if !matches!(view.report.map.key, "lake" | "divide") {
            return Calls::default();
        }
        let clock = view.world.graph().now();
        let sun = Sun::at(view.report, clock);
        self.at(banks, view, clock, sun)
    }

    fn at(&mut self, banks: &Banks, view: View<'_>, clock: Time, sun: Sun) -> Calls {
        let View {
            world, report, eye, ..
        } = view;
        let Some(woods) = &report.woods else {
            return Calls::default();
        };
        let graph = world.graph();
        let now = clock.seconds();
        if self.last.is_some_and(|last| now < last || now > last + 30.) {
            *self = Self::default();
        }
        self.last = Some(now);
        self.habitat.settle(
            woods,
            banks,
            report.map.key == "lake",
            eye,
            now,
            &mut self.callers,
        );
        self.nearby.clear();
        let guests = report.remote.iter().flat_map(|r| &r.guests);
        self.nearby.extend(
            report
                .crafts
                .iter()
                .chain(guests)
                .filter_map(Disturbance::from),
        );
        let ports = world.ports();
        let air = graph.look(&ports.air);
        song::advance(&mut self.callers, now, &self.nearby, |c| {
            let local = air.at(c.at, c.height, clock);
            Conditions {
                sun,
                celsius: local.temperature - 273.15,
                wind: DVec3::from(local.wind).length(),
                rain: if report.falling.misses(c.at) {
                    0.
                } else {
                    report.falling.rain * 3600.
                },
            }
        });
        self.paths(&view, now)
    }

    fn paths(&mut self, view: &View<'_>, now: f64) -> Calls {
        let View {
            world,
            report,
            eye,
            listener,
            velocity,
            underwater,
        } = *view;
        let mut voices = Calls::default();
        for c in &mut self.callers {
            let Some((p, offset, level)) = c.heard(eye, now) else {
                continue;
            };
            let cover = c.screen.update(now, || {
                obstruction(listener, offset, |_, end| {
                    blocked_over(
                        report,
                        None,
                        c.at,
                        eye.translated(end.to_array()),
                        |point| self.ground.height(world, point, now),
                    )
                })
            });
            voices.push(
                p.id,
                Path::new(listener, offset, -velocity, underwater).occluded(cover),
                p.kind.take(p.take),
                now - p.start,
                level,
            );
        }
        voices
    }
}
